# C4 Reference Model Coverage Matrix

> Generated from `coverage-matrix.json` by `verification/c4/check-coverage.py --write`. Do not hand-edit; `--check` fails when this file is out of sync.

Schema version: 1 - Generated: 2026-12-17 - Registry: `rule-registry.json` - Matrix base commit: `e27f6ddc0d0ae74e1f6456d84988c8f2f97ec86c`

Scope: C4 reference model coverage across domains D1-D8; D2 coverage complete across the 40 discovery proposals (A-I: adena/items/stacks, inventory capacity/slots/weight/pickup, drops/spoil/Deep Blue/scatter, NPC shops/tax/buy/sell, warehouse capacity/fee/conservation/eligibility, player trade eligibility/escrow/settlement/capacity, craft recipe/level/limits/station, enchant target/chance/safe/outcome/crystal, private-store limits/settlement); D6 social/events and D7 quests/NPC/content coverage (54 D6 rules, 34 D7 rules) stacked on the D2 coverage head; D1+D8 coverage completion (all 35 proposed D1 rules and D8 cross-cutting areas; 51 D1 rules, 3 D8 rules); D3 combat/skills/shots and D4 world remain as registered; runtime gaps are recorded as open/partial with issues.

## Summary

- Rows: **258**
- Registry rules mapped: **199**
- Open-gap rows: **63**
- Data-verified rows: **26**
- Out-of-scope boundaries: **10**
- Domains present: **8/8**
- Unmapped rows: **0** (enforced by `check-coverage.py`)

### Rows by domain

| Domain | Name | Rows | Registry rules | Open-gap | Data-verified | Out-of-scope |
| --- | --- | --- | --- | --- | --- | --- |
| D1 | Progression & rewards | 57 | 51 | 6 | 0 | 0 |
| D2 | Economy / inventory / trade / items | 46 | 40 | 9 | 2 | 0 |
| D3 | Combat / stats / skills / effects / enchant | 22 | 11 | 11 | 0 | 0 |
| D4 | World / actor rules | 14 | 6 | 7 | 0 | 1 |
| D5 | PvP / karma / PK, party / raid | 6 | 0 | 6 | 0 | 0 |
| D6 | Social / events | 62 | 54 | 13 | 4 | 2 |
| D7 | Quests / NPC / content rules | 39 | 34 | 11 | 16 | 1 |
| D8 | Data & cross-cutting | 12 | 3 | 0 | 4 | 6 |
| **Total** | | **258** | **199** | **63** | **26** | **10** |

### Rows by classification

| Classification | Rows | Definition |
| --- | --- | --- |
| `proven` | 12 | Lean 4 theorems prove the rule model and the rule is classified proven; requires a Lean module and non-empty theorem evidence. |
| `refined` | 0 | A Lean refinement theorem links an extracted Rust implementation to the proven model; requires Lean module/theorems plus refinement module/theorems. |
| `tested-only` | 119 | Behaviour is pinned by oracle vectors (or a documented vectors field) but not fully proven; required for runtime f64 paths. |
| `modeled-invariant` | 28 | The rule or invariant is expressed as a Lean model without a full behavioural proof. |
| `data-verified` | 26 | Reference data or a verification process control is verified by auditable evidence (data audit, oracle vectors or checker evidence). |
| `out-of-scope` | 10 | Implementation/platform boundary intentionally excluded from the C4 reference/Lean model; requires an explicit reason. |
| `open-gap` | 63 | Not yet modelled/registered or a known open gap; requires a concrete plan and, where known, an issue. |

### Status vocabulary for Lean, refinement and gap fields

| Vocabulary | Status | Meaning |
| --- | --- | --- |
| leanStatus | `proven` | Lean definitions and proofs are build/audit clean in the named module. |
| leanStatus | `proven-component` | A verified component is proven (for example level resolution/award capping) while the data table itself is reference-compared. |
| leanStatus | `modeled-invariant` | Lean model/invariant exists without a full proof. |
| leanStatus | `not-modeled` | No Lean model yet. |
| leanStatus | `not-applicable` | Out-of-scope boundary or non-Lean process control; no Lean model applies. |
| refinementStatus | `proven` | A refinement theorem links the extracted Rust implementation to the proven model. |
| refinementStatus | `partial` | Refinement covers a named subset (for example rounding only) and leaves other helpers unrefined. |
| refinementStatus | `none` | No Aeneas/refinement bridge exists for this rule. |
| refinementStatus | `open` | Refinement bridge planned or in progress. |
| refinementStatus | `not-applicable` | Out-of-scope boundary or process control; no refinement applies. |
| gapStatus | `closed` | No open implementation discrepancy for the in-scope rule; reference divergences are recorded. |
| gapStatus | `partial` | Part of the rule or an edge path has a known gap/edge documented; no blanket closure. |
| gapStatus | `open` | Known open gap, usually with an issue or plan. |
| gapStatus | `planned` | Coverage work not yet performed; tracked by the row plan and issue. |
| gapStatus | `not-applicable` | Out-of-scope boundary; no gap status applies. |

## Out-of-scope boundaries

| Row | Domain | Area | Justification | Owner |
| --- | --- | --- | --- | --- |
| `D4.oos-bot-ai` | D4 | Out-of-scope: bot AI, planner, wish and knowledge systems | Parked bot track: bot AI/planner/wish/knowledge systems are implementation/simulation behaviour, not C4 reference rules; excluded from the C4 Lean model and matrix rule coverage. Pure kernels in l2-bot-*, l2-planner-* and l2-wish-* remain tracked in their own issues. | lead |
| `D8.oos-network-protocols` | D8 | Out-of-scope: network protocols and packet bytes | Network protocols and packet bytes are implementation wire behavior, not C4 rule semantics; excluded from the C4 reference/Lean model (protocol parity may use separate tests). | lead |
| `D8.oos-sqlite-persistence` | D8 | Out-of-scope: SQLite and persistence implementation | SQLite schema and persistence implementation are storage behavior, not a C4 rule; excluded from the C4 reference/Lean model (data-rule invariants remain in D2). | lead |
| `D8.oos-event-loop` | D8 | Out-of-scope: event loop, timers and scheduler | Event loop, timer and scheduler implementation is runtime architecture, not C4 rule semantics; excluded from the C4 reference/Lean model. | lead |
| `D8.oos-ui-localization` | D8 | Out-of-scope: UI, HTML and localization | UI, HTML and localization behavior is presentation, not C4 rule semantics; excluded from the C4 reference/Lean model. | lead |
| `D8.oos-anticheat-security` | D8 | Out-of-scope: anticheat and security | Anticheat and security enforcement are platform/policy behavior, not C4 rule semantics; excluded from the C4 reference/Lean model. | lead |
| `D8.oos-performance` | D8 | Out-of-scope: performance as such | Performance engineering and benchmarks are non-functional concerns, not C4 rule semantics; excluded from the C4 reference/Lean model. | lead |
| `D6.oos-bot-clan-simulation` | D6 | Out-of-scope: bot clan simulation and event scripts | L2Solo bot simulation/autonomy policy (autonomous clan goals/equipment/raid planning, war director/grievance/ceasefire, dues/contribution, bot siege readiness/tactics, bot clan-hall finance and Seven Signs bot voting/travel) is not C4 semantics. | cov-d67 |
| `D6.oos-event-timers-scripts` | D6 | Out-of-scope: bot clan simulation and event scripts | Scheduling, timers, dialog scripts and presentation are handled by D8 event-loop/UI boundaries and platform code; rule-level state/formulas/eligibility stay in D6. | cov-d67 |
| `D7.oos-full-quest-scripts` | D7 | Out-of-scope: full per-quest scripts | 180 defined / 164 active quests are content-defined handlers; proving each script line-by-line in Lean is high-churn and low-ROI, and l2-quest-core is not an Aeneas extraction target. D7 models generic engines, representative invariants and data audits. | cov-d67 |

## Domains


### D1 - Progression & rewards

Goal scope: All EXP/SP sources, cap/max-level, death/karma/PK-loss, resurrection (single/mass/pet), party/raid/command-channel, quest rewards/state, pet/servitor shares, Strong Type, event/rates/presets, experience table 1-78.

#### Area inventory

| Area | Rows |
| --- | --- |
| EXP/SP award sources and kill rewards | `exp.acquired_exp`, `exp.level_gap_factor`, `exp.overhit_bonus`, `exp.kill_pipeline_rounding`, `D1.sp-sources-caps`, `exp.kill_reward_eligibility`, `exp.exp_mul_application`, `sp.give_sp_skill` |
| Level cap, max-level and award clamping | `progression.max_level`, `progression.exp_cap_award`, `progression.level_resolution`, `progression.overcap_policy`, `D1.level-cap-award-clamping`, `progression.level_up_skills` |
| Death, karma and PK loss | `death.exp_loss_brackets`, `death.quarter_penalty`, `death.level_interval_rounding`, `death.lucky_protection`, `death.no_penalty_contexts`, `death.penalty_context_derivation`, `death.karma_item_drop`, `karma.exp_wash`, `pvp.kill_tally`, `D1.karma-pk-death-loss`, `death.npc_kill_item_drop` |
| Resurrection (single, mass, pet) | `resurrect.restore_percent`, `resurrect.skill_recovery`, `resurrect.mass`, `resurrect.pet`, `resurrect.death_restoration`, `resurrect.entitlement_lifecycle`, `D1.mass-pet-resurrection` |
| Party, raid and command-channel rewards | `exp.party_bonus_table`, `exp.party_valid_cutoff`, `exp.party_shares`, `party.group_scope` |
| Quest rewards and progression state | `quest.reward_scaling`, `quest.adena_scaling`, `quest.state_machine`, `quest.item_rewards`, `quest.kill_credit`, `quest.beginner_reward_policy`, `quest.clan_sp_reward` |
| Pet and servitor reward shares | `servitor.exp_penalty`, `D1.pet-servitor-shares`, `pet.owner_share`, `pet.damage_share`, `pet.level_penalty`, `pet.xp_rates_and_caps`, `pet.death_loss`, `pet.reward_pipeline` |
| Strong Type reward scaling | `exp.strong_type_reward` |
| Event, rate and preset scaling | `rates.progression_profile`, `rates.preset_normalization`, `D1.event-rates-presets`, `event.seven_signs_festival_kill` |
| Experience table 1-78 | `exp.experience_table` |

#### Rows

| Row | Rule ID | Area | Classification | In scope | Lean | Refinement | Vectors | Gap | Owner | Issue |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `exp.acquired_exp` | `exp.acquired_exp` | EXP/SP award sources and kill rewards | tested-only | yes | proven | none | 1 | closed | lead | - |
| `exp.strong_type_reward` | `exp.strong_type_reward` | Strong Type reward scaling | tested-only | yes | proven | none | 2 | closed | lead | - |
| `exp.level_gap_factor` | `exp.level_gap_factor` | EXP/SP award sources and kill rewards | tested-only | yes | proven | none | 1 | closed | lead | - |
| `exp.overhit_bonus` | `exp.overhit_bonus` | EXP/SP award sources and kill rewards | tested-only | yes | proven | none | 1 | partial | lead | - |
| `exp.kill_pipeline_rounding` | `exp.kill_pipeline_rounding` | EXP/SP award sources and kill rewards | tested-only | yes | proven | none | 1 | partial | lead | - |
| `exp.party_bonus_table` | `exp.party_bonus_table` | Party, raid and command-channel rewards | tested-only | yes | proven | none | 1 | closed | lead | - |
| `exp.party_valid_cutoff` | `exp.party_valid_cutoff` | Party, raid and command-channel rewards | tested-only | yes | proven | none | 1 | closed | lead | - |
| `exp.party_shares` | `exp.party_shares` | Party, raid and command-channel rewards | tested-only | yes | proven | none | 1 | closed | lead | - |
| `death.exp_loss_brackets` | `death.exp_loss_brackets` | Death, karma and PK loss | proven | yes | proven | proven | 1 | closed | lead | - |
| `death.quarter_penalty` | `death.quarter_penalty` | Death, karma and PK loss | proven | yes | proven | proven | 1 | partial | lead | [#295](https://github.com/TON14/L2Solo/issues/295) |
| `death.level_interval_rounding` | `death.level_interval_rounding` | Death, karma and PK loss | tested-only | yes | proven | partial | 1 | closed | lead | - |
| `death.lucky_protection` | `death.lucky_protection` | Death, karma and PK loss | tested-only | yes | proven | none | 1 | closed | lead | - |
| `death.no_penalty_contexts` | `death.no_penalty_contexts` | Death, karma and PK loss | tested-only | yes | proven | none | 1 | partial | lead | [#295](https://github.com/TON14/L2Solo/issues/295) |
| `death.penalty_context_derivation` | `death.penalty_context_derivation` | Death, karma and PK loss | tested-only | yes | not-modeled | none | 1 | partial | m2-2 | [#295](https://github.com/TON14/L2Solo/issues/295) |
| `death.karma_item_drop` | `death.karma_item_drop` | Death, karma and PK loss | tested-only | yes | not-modeled | none | 1 | partial | m2-2 | [#295](https://github.com/TON14/L2Solo/issues/295) |
| `quest.reward_scaling` | `quest.reward_scaling` | Quest rewards and progression state | tested-only | yes | proven | none | 1 | closed | lead | - |
| `resurrect.restore_percent` | `resurrect.restore_percent` | Resurrection (single, mass, pet) | tested-only | yes | proven | none | 1 | partial | lead | [#295](https://github.com/TON14/L2Solo/issues/295) |
| `resurrect.skill_recovery` | `resurrect.skill_recovery` | Resurrection (single, mass, pet) | tested-only | yes | proven | none | 1 | partial | m2-3-resurrect | [#295](https://github.com/TON14/L2Solo/issues/295) |
| `resurrect.mass` | `resurrect.mass` | Resurrection (single, mass, pet) | tested-only | yes | proven | none | 1 | open | m2-3-resurrect | [#295](https://github.com/TON14/L2Solo/issues/295) |
| `resurrect.pet` | `resurrect.pet` | Resurrection (single, mass, pet) | tested-only | yes | proven | none | 1 | open | m2-3-resurrect | [#295](https://github.com/TON14/L2Solo/issues/295) |
| `resurrect.death_restoration` | `resurrect.death_restoration` | Resurrection (single, mass, pet) | tested-only | yes | proven | none | 1 | partial | m2-3-resurrect | [#295](https://github.com/TON14/L2Solo/issues/295) |
| `resurrect.entitlement_lifecycle` | `resurrect.entitlement_lifecycle` | Resurrection (single, mass, pet) | tested-only | yes | proven | none | 1 | partial | m2-3-resurrect | [#295](https://github.com/TON14/L2Solo/issues/295) |
| `exp.experience_table` | `exp.experience_table` | Experience table 1-78 | tested-only | yes | proven-component | proven | 1 | closed | lead | - |
| `progression.max_level` | `progression.max_level` | Level cap, max-level and award clamping | proven | yes | proven | proven | 1 | closed | m2-d1 | - |
| `progression.exp_cap_award` | `progression.exp_cap_award` | Level cap, max-level and award clamping | proven | yes | proven | proven | 1 | closed | m2-d1 | - |
| `progression.level_resolution` | `progression.level_resolution` | Level cap, max-level and award clamping | proven | yes | proven | proven | 1 | closed | m2-d1 | - |
| `progression.overcap_policy` | `progression.overcap_policy` | Level cap, max-level and award clamping | tested-only | yes | not-modeled | none | 1 | partial | m2-d1 | - |
| `rates.progression_profile` | `rates.progression_profile` | Event, rate and preset scaling | tested-only | yes | not-modeled | none | 1 | partial | m2-d1 | - |
| `rates.preset_normalization` | `rates.preset_normalization` | Event, rate and preset scaling | tested-only | yes | not-modeled | none | 1 | partial | m2-d1 | - |
| `quest.adena_scaling` | `quest.adena_scaling` | Quest rewards and progression state | tested-only | yes | proven | none | 1 | closed | m2-d1 | - |
| `karma.exp_wash` | `karma.exp_wash` | Death, karma and PK loss | tested-only | yes | proven | none | 1 | partial | m2-d1 | [#295](https://github.com/TON14/L2Solo/issues/295) |
| `pvp.kill_tally` | `pvp.kill_tally` | Death, karma and PK loss | tested-only | yes | proven | none | 1 | partial | m2-d1 | [#332](https://github.com/TON14/L2Solo/issues/332) |
| `servitor.exp_penalty` | `servitor.exp_penalty` | Pet and servitor reward shares | proven | yes | proven | none | 1 | open | m2-d1 | [#322](https://github.com/TON14/L2Solo/issues/322) |
| `D1.sp-sources-caps` | - | EXP/SP award sources and kill rewards | open-gap | yes | not-modeled | none | - | partial | cov-d1d8 | [#341](https://github.com/TON14/L2Solo/issues/341) |
| `D1.level-cap-award-clamping` | - | Level cap, max-level and award clamping | open-gap | yes | not-modeled | none | - | partial | cov-d1d8 | [#287](https://github.com/TON14/L2Solo/issues/287) |
| `D1.karma-pk-death-loss` | - | Death, karma and PK loss | open-gap | yes | not-modeled | none | - | partial | cov-d1d8 | [#295](https://github.com/TON14/L2Solo/issues/295) |
| `D1.mass-pet-resurrection` | - | Resurrection (single, mass, pet) | open-gap | yes | not-modeled | none | 1 | open | cov-d1d8 | [#295](https://github.com/TON14/L2Solo/issues/295) |
| `D1.pet-servitor-shares` | - | Pet and servitor reward shares | open-gap | yes | not-modeled | none | - | open | cov-d1d8 | [#322](https://github.com/TON14/L2Solo/issues/322) |
| `D1.event-rates-presets` | - | Event, rate and preset scaling | open-gap | yes | not-modeled | none | - | partial | cov-d1d8 | [#333](https://github.com/TON14/L2Solo/issues/333) |
| `progression.level_up_skills` | `progression.level_up_skills` | Level cap, max-level and award clamping | tested-only | yes | proven | none | 1 | closed | cov-d1d8 | - |
| `exp.kill_reward_eligibility` | `exp.kill_reward_eligibility` | EXP/SP award sources and kill rewards | tested-only | yes | proven | none | 1 | partial | cov-d1d8 | [#291](https://github.com/TON14/L2Solo/issues/291) |
| `exp.exp_mul_application` | `exp.exp_mul_application` | EXP/SP award sources and kill rewards | tested-only | yes | proven | none | 1 | closed | cov-d1d8 | - |
| `sp.give_sp_skill` | `sp.give_sp_skill` | EXP/SP award sources and kill rewards | tested-only | yes | proven | none | 1 | open | cov-d1d8 | [#341](https://github.com/TON14/L2Solo/issues/341) |
| `party.group_scope` | `party.group_scope` | Party, raid and command-channel rewards | tested-only | yes | not-modeled | none | 1 | closed | cov-d1d8 | - |
| `death.npc_kill_item_drop` | `death.npc_kill_item_drop` | Death, karma and PK loss | tested-only | yes | not-modeled | none | 1 | open | cov-d1d8 | [#342](https://github.com/TON14/L2Solo/issues/342) |
| `quest.state_machine` | `quest.state_machine` | Quest rewards and progression state | tested-only | yes | proven | none | 1 | partial | cov-d1d8 | [#327](https://github.com/TON14/L2Solo/issues/327) |
| `quest.item_rewards` | `quest.item_rewards` | Quest rewards and progression state | tested-only | yes | proven | none | 1 | partial | cov-d1d8 | [#292](https://github.com/TON14/L2Solo/issues/292) |
| `quest.kill_credit` | `quest.kill_credit` | Quest rewards and progression state | tested-only | yes | proven | none | 1 | partial | cov-d1d8 | [#298](https://github.com/TON14/L2Solo/issues/298) |
| `quest.beginner_reward_policy` | `quest.beginner_reward_policy` | Quest rewards and progression state | tested-only | yes | proven | none | 1 | closed | cov-d1d8 | - |
| `quest.clan_sp_reward` | `quest.clan_sp_reward` | Quest rewards and progression state | tested-only | yes | proven | none | 1 | open | cov-d1d8 | [#292](https://github.com/TON14/L2Solo/issues/292) |
| `pet.owner_share` | `pet.owner_share` | Pet and servitor reward shares | tested-only | yes | proven | none | 1 | open | cov-d1d8 | [#322](https://github.com/TON14/L2Solo/issues/322) |
| `pet.damage_share` | `pet.damage_share` | Pet and servitor reward shares | tested-only | yes | proven | none | 1 | open | cov-d1d8 | [#322](https://github.com/TON14/L2Solo/issues/322) |
| `pet.level_penalty` | `pet.level_penalty` | Pet and servitor reward shares | tested-only | yes | proven | none | 1 | open | cov-d1d8 | [#322](https://github.com/TON14/L2Solo/issues/322) |
| `pet.xp_rates_and_caps` | `pet.xp_rates_and_caps` | Pet and servitor reward shares | tested-only | yes | proven | none | 1 | open | cov-d1d8 | [#322](https://github.com/TON14/L2Solo/issues/322) |
| `pet.death_loss` | `pet.death_loss` | Pet and servitor reward shares | tested-only | yes | proven | none | 1 | open | cov-d1d8 | [#322](https://github.com/TON14/L2Solo/issues/322) |
| `pet.reward_pipeline` | `pet.reward_pipeline` | Pet and servitor reward shares | tested-only | yes | proven | none | 1 | open | cov-d1d8 | [#322](https://github.com/TON14/L2Solo/issues/322) |
| `event.seven_signs_festival_kill` | `event.seven_signs_festival_kill` | Event, rate and preset scaling | tested-only | yes | not-modeled | none | 1 | open | cov-d1d8 | [#333](https://github.com/TON14/L2Solo/issues/333) |

#### Row details

##### `exp.acquired_exp` - Acquired base EXP = level^2 * reward coefficient

- Rule mapping: registry rule `exp.acquired_exp`
- Area: EXP/SP award sources and kill rewards
- In scope: yes
- Formula: acquiredExp = level^2 * rewardExpCoefficient
- Model: C4Spec.Rewards.calcAcquiredExpRat/Nat exact rational model (level^2 * coefficient); runtime f64 multiplication then later rounding.
- C4 authority: C4 client/public C4 > public C4 reference emulators > NodeL2 lineage formula > pre-cutover L2Solo JS reference
- Semantic owner: l2-cold-world-core (rewards); row owner: lead
- Public citations: `nodel2-formulas`, `lisvus-attackable`, `mobius-attackable`, `l2solo-js-formulas`, `l2solo-js-model-npc`, `l2solo-js-npc-data`, `l2solo-js-legacy-npc-data`, `l2solo-js-npcs-data`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Rewards.lean`; status `proven`; theorems `C4Spec.Proofs.Rewards.calcAcquiredExpRat_nonneg`, `C4Spec.Proofs.Rewards.calcAcquiredExpRat_mono_level`, `C4Spec.Proofs.Rewards.calcAcquiredExpRat_natCast`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/exp-acquired.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/rewards.rs::calc_acquired_exp`; runtime: `crates/l2-server/src/game_server/progression.rs::grant_kill_experience`, `crates/l2-server/src/game_server/party_rewards.rs::grant_party_kill_experience`, `crates/l2-cold-world-core/src/rewards.rs::progression_for_fight`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Formulas.js`, `src/GameServer/Model/Npc.js`; symbols `calcAcquiredExp`, `fetchAcquiredExp`
- Data audit: Reference data comparison against Lisvus NPC rows and Mobius C4 NPC XML in npc-coefficient-comparison.json; coefficient and Strong Type effective values audited for NPCs 794, 798, 5198 and 1.
- Gap status: `closed` - Acquired EXP formula matches references; G-02 Strong Type reward gap fixed in PR #434; cold-bot level^2 note (issue 302) is parked bot-track scope.
- Issue: none

##### `exp.strong_type_reward` - Strong Type maxHpMul scales NPC EXP/SP rewards

- Rule mapping: registry rule `exp.strong_type_reward`
- Area: Strong Type reward scaling
- In scope: yes
- Formula: effectiveExp = level^2 * rewardExpCoefficient * maxHpMul; effectiveSp = rewardSp * maxHpMul
- Model: C4Spec.Rewards.calcAcquiredExpRat/Nat model with integer maxHpMul applied to base EXP/SP; runtime f64 coefficient product.
- C4 authority: C4 client/public C4 > public C4 reference emulators > NodeL2 lineage formula > pre-cutover L2Solo JS reference
- Semantic owner: l2-cold-world-core (rewards) + l2-server NPC template loading; row owner: lead
- Public citations: `l2solo-js-npc`, `l2solo-js-npc-skills`, `l2solo-js-npc-skills-data`, `l2solo-js-npc-data`, `l2solo-js-legacy-npc-data`, `l2solo-js-npcs-data`, `lisvus-npc-instance`, `lisvus-npcskills-sql`, `lisvus-npc-sql`, `mobius-npc-20700`, `mobius-npc-18300`, `mobius-npc-20000`, `mobius-npc`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Rewards.lean`; status `proven`; theorems `C4Spec.Proofs.Rewards.calcAcquiredExpRat_mono_level`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/exp-acquired.json`, `oracle-vectors/npc-coefficient-comparison.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/rewards.rs::progression_for_fight`; runtime: `crates/l2-server/src/game_server/progression.rs::grant_kill_experience`, `crates/l2-server/src/game_server/party_rewards.rs::grant_party_kill_experience`, `crates/l2-server/src/data_loader.rs::apply_npc_strong_type_max_hp_muls`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Npc/Npc.js`, `src/GameServer/Npc/NpcSkills.js`, `data/Npcs/Skills/c4_mobius_monsters.json`; symbols `fetchRewardMaxHpMultiplier`, `templateMaxHpMultiplierFor`
- Data audit: NPC Strong Type skill data (4303..4311) in data/Npcs/Skills and quest NPC skill rows audited; effective EXP/SP pinned for NPCs 794, 798, 5198 and quest NPC 919.
- Gap status: `closed` - G-02 fixed in PR #434 (commit 0a5f4a7e1); Strong Type data agreement recorded. Hot NPC combat max HP and cold spot scaling are covered by npc.strong_type_max_hp (issue 316).
- Issue: none
- Cross domains: D3

##### `exp.level_gap_factor` - Level-gap EXP/SP penalty (5/6)^(gap-5) for gap > 5

- Rule mapping: registry rule `exp.level_gap_factor`
- Area: EXP/SP award sources and kill rewards
- In scope: yes
- Formula: factor = gap > 5 ? (5/6)^(gap-5) : 1; gap = killerLevel - targetLevel
- Model: C4Spec.Rewards.gapFactor exact rational model of (5/6)^(gap-5) or 1; runtime f64 powf.
- C4 authority: C4 client/public C4 > public C4 reference emulators > pre-cutover L2Solo JS reference
- Semantic owner: l2-cold-world-core (rewards); row owner: lead
- Public citations: `l2solo-js-mob-experience`, `lisvus-attackable`, `mobius-attackable`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Rewards.lean`; status `proven`; theorems `C4Spec.Proofs.Rewards.gapFactor_of_le`, `C4Spec.Proofs.Rewards.gapFactor_of_gt`, `C4Spec.Proofs.Rewards.gapFactor_le_one`, `C4Spec.Proofs.Rewards.gapFactor_antitone_killer`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/exp-level-gap.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/rewards.rs::mob_experience_rewards`; runtime: `crates/l2-cold-world-core/src/rewards.rs::kill_base_rewards`, `crates/l2-server/src/game_server/progression.rs::grant_kill_experience`, `crates/l2-server/src/game_server/party_rewards.rs::grant_party_kill_experience`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Progression/MobExperience.js`; symbols `gapFactor`, `rewards`
- Data audit: No rule-owned data table; formula-only. Reference default config values audited through citations (Lisvus/Mobius).
- Gap status: `closed` - Boundaries match references and pre-cutover JS; reference divergences recorded in gap-report section 3.
- Issue: none

##### `exp.overhit_bonus` - Overhit bonus ratio capped at 25% and Math.round bonus

- Rule mapping: registry rule `exp.overhit_bonus`
- Area: EXP/SP award sources and kill rewards
- In scope: yes
- Formula: bonusRatio = min(0.25, overhitDamage / targetMaxHp); bonusExp = Math.round(baseExp * bonusRatio); adjustedExp = baseExp + bonusExp; eligible = bonusExp > 0
- Model: C4Spec.Rewards.overhitRatio/overhitBonus/adjustedExp/roundHalfUp exact rational model; runtime f64 ratio divide and Math.round.
- C4 authority: C4 client/public C4 > public C4 reference emulators > pre-cutover L2Solo JS reference
- Semantic owner: l2-cold-world-core (rewards); row owner: lead
- Public citations: `l2solo-js-overhit`, `l2solo-js-npc-died`, `lisvus-attackable`, `mobius-attackable`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Rewards.lean`; status `proven`; theorems `C4Spec.Proofs.Rewards.overhitRatio_le_quarter`, `C4Spec.Proofs.Rewards.overhitRatio_eq_quarter_of_ge`, `C4Spec.Proofs.Rewards.overhitBonus_spec`, `C4Spec.Proofs.Rewards.adjustedExp_ge_base`, `C4Spec.Proofs.Rewards.roundHalfUp_spec`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/exp-overhit.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/rewards.rs::resolve_overhit`; runtime: `crates/l2-cold-world-core/src/rewards.rs::kill_base_rewards`, `crates/l2-server/src/game_server/progression.rs::grant_kill_experience`, `crates/l2-server/src/game_server/party_rewards.rs::grant_party_kill_experience`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Progression/OverhitReward.js`, `src/GameServer/Actor/Generics/NpcDied.js`; symbols `resolveContext`, `MAX_BONUS_RATIO`
- Data audit: No rule-owned data table; formula-only.
- Gap status: `partial` - G-06 low-severity overhit context consumption edge when no party participant qualifies; no active numeric mismatch.
- Issue: none
- Cross domains: D3

##### `exp.kill_pipeline_rounding` - Kill reward ordering and per-member rate/expMul rounding

- Rule mapping: registry rule `exp.kill_pipeline_rounding`
- Area: EXP/SP award sources and kill rewards
- In scope: yes
- Formula: gap -> overhit -> sharesForLevels(gapAdjusted) -> per member round(share * expRate * expMul) and round(share * spRate); 361 iff overhit.eligible
- Model: C4Spec.Rewards pipeline models and C4Spec.Party share/rounding models; runtime f64 ordering then round-half-up.
- C4 authority: C4 client/public C4 > public C4 reference emulators > pre-cutover L2Solo JS reference
- Semantic owner: l2-cold-world-core (rewards) + l2-server progression/party_rewards; row owner: lead
- Public citations: `l2solo-js-npc-died`, `l2solo-js-mob-experience`, `l2solo-js-overhit`, `l2solo-js-party-math`, `l2solo-js-experience-reward`, `lisvus-attackable`, `lisvus-party`, `mobius-attackable`, `l2solo-rust-c4-rules-verified`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Rewards.lean`; status `proven`; theorems `C4Spec.Proofs.Rewards.roundHalfUpClamped_spec_of_nonneg`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/exp-kill-pipeline.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/rewards.rs::kill_base_rewards`, `crates/l2-cold-world-core/src/rewards.rs::scale_kill_reward`, `crates/l2-cold-world-core/src/rewards.rs::solo_kill_experience`, `crates/l2-party-core/src/shares.rs::party_kill_rewards`; runtime: `crates/l2-server/src/game_server/progression.rs::grant_kill_experience`, `crates/l2-server/src/game_server/party_rewards.rs::grant_party_kill_experience`, `crates/l2-server/src/game_server/death.rs::SYSTEM_MESSAGE_OVERHIT`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Actor/Generics/NpcDied.js`, `src/GameServer/Actor/Generics/ExperienceReward.js`; symbols `npcDied`, `experienceReward`
- Data audit: No dedicated table; representative party and pipeline rows pinned in exp-kill-pipeline.json and exp-party.json.
- Gap status: `partial` - G-05 pet/servitor reward pipeline absent (unimplemented feature, no active numeric mismatch); G-06 overhit context edge in party path; G-02 fixed in PR #434.
- Issue: none
- Cross domains: D3, D5

##### `exp.party_bonus_table` - Party EXP/SP bonus table for 1..9 members

- Rule mapping: registry rule `exp.party_bonus_table`
- Area: Party, raid and command-channel rewards
- In scope: yes
- Formula: partyBonus(memberCount) = table[clamp(memberCount, 1, 9) - 1]
- Model: C4Spec.Party.partyBonus 9-entry rational table and clampPartyCount model.
- C4 authority: C4 client/public C4 > public C4 reference emulators > pre-cutover L2Solo JS reference
- Semantic owner: l2-party-core (shares); row owner: lead
- Public citations: `l2solo-js-party-math`, `lisvus-party`, `mobius-party`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Party.lean`; status `proven`; theorems `C4Spec.Proofs.Party.partyBonus_nine`, `C4Spec.Proofs.Party.partyBonus_of_gt_nine`, `C4Spec.Proofs.Party.partyBonus_monotone`, `C4Spec.Proofs.Party.partyBonus_bounds`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/exp-party.json`
- Rust implementation: pureCore: `crates/l2-party-core/src/shares.rs::party_bonus`; runtime: `crates/l2-party-core/src/shares.rs::shares_for_levels`, `crates/l2-server/src/game_server/party_rewards.rs::grant_party_kill_experience`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Actor/PartyRewardMath.js`; symbols `partyBonus`
- Data audit: No data table; 9-entry bonus table transcribed from Lisvus and pre-cutover JS.
- Gap status: `closed` - 9-entry table matches Lisvus/JS; Mobius 8-entry divergence recorded in gap-report section 3.
- Issue: none
- Cross domains: D5

##### `exp.party_valid_cutoff` - Party level-cutoff eligibility via marginal bonus

- Rule mapping: registry rule `exp.party_valid_cutoff`
- Area: Party, raid and command-channel rewards
- In scope: yes
- Formula: cutoff = sum(normalizedLevel(level)^2) * (1 - 1/(1 + partyBonus(n) - partyBonus(n-1))); valid iff normalizedLevel^2 >= cutoff
- Model: C4Spec.Party.cutoffFactor/validCutoff/validMemberIndexes model; runtime f64 marginal-bonus cutoff.
- C4 authority: C4 client/public C4 > public C4 reference emulators > pre-cutover L2Solo JS reference
- Semantic owner: l2-party-core (shares); row owner: lead
- Public citations: `l2solo-js-party-math`, `lisvus-party`, `lisvus-config`, `mobius-party`, `mobius-player-ini`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Party.lean`; status `proven`; theorems `C4Spec.Proofs.Party.validMemberIndexes_bounded`, `C4Spec.Proofs.Party.validMemberIndexes_sorted`, `C4Spec.Proofs.Party.validMemberIndexes_nonempty`, `C4Spec.Proofs.Party.validCount_pos`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/exp-party.json`
- Rust implementation: pureCore: `crates/l2-party-core/src/shares.rs::valid_member_indexes`; runtime: `crates/l2-party-core/src/shares.rs::shares_for_levels`, `crates/l2-server/src/game_server/party_rewards.rs::reward_participants`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Actor/PartyRewardMath.js`; symbols `validMemberIndexes`
- Data audit: Config defaults audited: Lisvus percentage cutoff 3.0 versus Mobius level cutoff 20; formula-only.
- Gap status: `closed` - Lisvus AUTO marginal-bonus formula matches; Mobius/config divergences recorded in gap-report section 3.
- Issue: none
- Cross domains: D5

##### `exp.party_shares` - Party shares by squared level with Math.round

- Rule mapping: registry rule `exp.party_shares`
- Area: Party, raid and command-channel rewards
- In scope: yes
- Formula: weight = level^2 / sum(valid level^2); share = max(0, Math.round(base * partyBonus(validCount) * weight))
- Model: C4Spec.Party.shareWeight/rawShare/roundedShare rational model; runtime f64 weights and Math.round.
- C4 authority: C4 client/public C4 > public C4 reference emulators > pre-cutover L2Solo JS reference
- Semantic owner: l2-party-core (shares); row owner: lead
- Public citations: `l2solo-js-party-math`, `l2solo-js-experience-reward`, `lisvus-party`, `mobius-party`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Party.lean`; status `proven`; theorems `C4Spec.Proofs.Party.shares_weights_sum_to_one`, `C4Spec.Proofs.Party.roundedShare_spec`, `C4Spec.Proofs.Party.roundedShare_nonneg`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/exp-party.json`
- Rust implementation: pureCore: `crates/l2-party-core/src/shares.rs::shares_for_levels`, `crates/l2-party-core/src/shares.rs::scale_share`; runtime: `crates/l2-server/src/game_server/party_rewards.rs::grant_party_kill_experience`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Actor/PartyRewardMath.js`, `src/GameServer/Actor/Generics/ExperienceReward.js`; symbols `sharesForLevels`, `experienceReward`
- Data audit: No rule-owned data table; formula-only.
- Gap status: `closed` - Squared-level shares and rounding match references; non-finite input edge documented in knownDivergences.
- Issue: none
- Cross domains: D5

##### `death.exp_loss_brackets` - Death EXP loss brackets 10% / 7% / 4%

- Rule mapping: registry rule `death.exp_loss_brackets`
- Area: Death, karma and PK loss
- In scope: yes
- Formula: bps = level <= 19 ? 1000 : level <= 39 ? 700 : 400
- Model: C4Lean.Proofs death_exp_loss_bps integer basis-point bracket model, also in C4Spec.DeathPenalty and refined by C4Refinement.DeathPenalty.
- C4 authority: C4 client/public C4 rule set > public C4 reference emulators > pre-cutover L2Solo JS reference (the canonical bracket rule is delegated to the verified integer helper)
- Semantic owner: l2-c4-rules-verified (death); row owner: lead
- Public citations: `l2solo-js-death-experience`, `l2solo-js-c4-rules-native`, `l2solo-rust-c4-rules-verified`, `lisvus-pc-death`, `mobius-player`, `mobius-experience-loss-data`, `mobius-experience-loss-xml`
- Lean: module `crates/l2-c4-rules-lean/C4Lean/Proofs.lean`; status `proven`; theorems `C4Lean.Proofs.death_exp_loss_bps_spec`
- Refinement: status `proven`; module `crates/l2-c4-refinement-lean/C4Refinement/DeathPenalty.lean`; theorems `C4Refinement.DeathPenalty.death_exp_loss_bps_refines`
- Oracle vectors: `oracle-vectors/death-exp-loss.json`
- Rust implementation: pureCore: `crates/l2-c4-rules-verified/src/lib.rs::death_exp_loss_bps`; runtime: `crates/l2-cold-world-core/src/death.rs::death_penalty`, `crates/l2-server/src/game_server/death.rs::on_player_died`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Progression/DeathExperience.js`, `src/GameServer/C4RulesNative.js`; symbols `calculateLoss`, `deathExpLossBps`
- Data audit: Bracket values derived from canonical C4 rule (10/7/4%); Lisvus/Mobius per-level death tables audited as reference divergences.
- Gap status: `closed` - Canonical 10/7/4 brackets proven and reference divergences recorded; runtime context wiring gap is on quarter/no-penalty rows (issue 295).
- Issue: none
- Cross domains: D5

##### `death.quarter_penalty` - Clan war / festival death EXP loss quartering

- Rule mapping: registry rule `death.quarter_penalty`
- Area: Death, karma and PK loss
- In scope: yes
- Formula: bps = floor(deathExpLossBps(level, false) / 4) when clanWar || festival
- Model: Integer basis-point model with quarter Bool: C4Lean.Proofs death_exp_loss_bps_spec, C4Spec.Proofs.DeathPenalty.deathExpLossBps_quarter and C4Refinement.DeathPenalty.death_exp_loss_bps_refines.
- C4 authority: C4 client/public C4 rule set > public C4 reference emulators > pre-cutover L2Solo JS reference
- Semantic owner: l2-c4-rules-verified (death); row owner: lead
- Public citations: `l2solo-js-death-experience`, `l2solo-rust-c4-rules-verified`, `lisvus-pc-death`, `mobius-player`
- Lean: module `crates/l2-c4-rules-lean/C4Lean/Proofs.lean`; status `proven`; theorems `C4Lean.Proofs.death_exp_loss_bps_spec`
- Refinement: status `proven`; module `crates/l2-c4-refinement-lean/C4Refinement/DeathPenalty.lean`; theorems `C4Refinement.DeathPenalty.death_exp_loss_bps_refines`
- Oracle vectors: `oracle-vectors/death-exp-loss.json`
- Rust implementation: pureCore: `crates/l2-c4-rules-verified/src/lib.rs::death_exp_loss_bps`; runtime: `crates/l2-cold-world-core/src/death.rs::death_penalty`, `crates/l2-server/src/game_server/death.rs::on_player_died`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Progression/DeathExperience.js`; symbols `calculateLoss`
- Data audit: No data table; quartering factor applied to bracket basis points.
- Gap status: `partial` - G-03 partial: clan_war is wired from outgoing SimClan war declarations (outgoing-only; runtime tests) and quarters death EXP loss; SimClan holds only bot-led clans and player RequestStartPledgeWar/StopPledgeWar requests are rejected (on_clan_war_request), so live quartering is reachable only from autonomous/bot SimClan declarations (plus synthetic tests) until player clan wars exist; festival has no participant model and remains unwired (issue 295).
- Issue: [#295](https://github.com/TON14/L2Solo/issues/295)
- Cross domains: D5, D6

##### `death.level_interval_rounding` - Death EXP loss interval selection and Math.round

- Rule mapping: registry rule `death.level_interval_rounding`
- Area: Death, karma and PK loss
- In scope: yes
- Formula: interval = level >= maxLevel ? table[maxLevel-1]-table[maxLevel-2] : table[level]-table[level-1]; loss = Math.round(interval * (bps/100) / 100)
- Model: C4Spec.DeathPenalty interval/rate/loss model plus C4Refinement.DeathPenalty.death_exp_loss_refines for the l2-c4-rules-verified rounding function; the l2-cold-world-core death_level_interval helper is not refined.
- C4 authority: C4 client/public C4 rule set > public C4 reference emulators > pre-cutover L2Solo JS reference
- Semantic owner: l2-c4-rules-verified (death) + l2-cold-world-core (death); row owner: lead
- Public citations: `l2solo-js-death-experience`, `l2solo-js-progression-cap`, `l2solo-rust-c4-rules-verified`, `lisvus-experience`, `mobius-experience-xml`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/DeathPenalty.lean`; status `proven`; theorems `C4Spec.Proofs.DeathPenalty.deathExpLossRate_spec`, `C4Spec.Proofs.DeathPenalty.deathExpLoss_eq_some`, `C4Spec.Proofs.DeathPenalty.deathLevelInterval_of_below_cap`, `C4Spec.Proofs.DeathPenalty.deathLevelInterval_at_isMaxLevel`, `C4Spec.Proofs.DeathPenalty.deathPenaltyLoss_le_interval`
- Refinement: status `partial`; module `crates/l2-c4-refinement-lean/C4Refinement/DeathPenalty.lean`; theorems `C4Refinement.DeathPenalty.death_exp_loss_refines`
- Oracle vectors: `oracle-vectors/death-exp-loss.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/death.rs::death_level_interval`, `crates/l2-cold-world-core/src/death.rs::death_experience_loss`, `crates/l2-c4-rules-verified/src/lib.rs::death_exp_loss`; runtime: `crates/l2-server/src/game_server/death.rs::on_player_died`, `crates/l2-cold-world-core/src/death.rs::death_penalty`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Progression/DeathExperience.js`, `src/GameServer/Progression/ProgressionCap.js`; symbols `levelInterval`, `calculateLoss`, `maxLevel`
- Data audit: Experience thresholds 1..78 and death-interval fixtures audited in death-exp-loss.json; 156/156 JS float-order cross-check for levels 1..78 normal and quartered.
- Gap status: `closed` - C4 levels 1..78 normal and quartered 156/156 match exact integer rounding; non-C4 maxLevel=1 edge documented in knownDivergences.
- Issue: none
- Cross domains: D5

##### `death.lucky_protection` - Lucky skill 194 prevents death EXP loss at low levels

- Rule mapping: registry rule `death.lucky_protection`
- Area: Death, karma and PK loss
- In scope: yes
- Formula: hasLuckyProtection(level, skill194) = level <= 4 && skill194; reason = 'lucky'
- Model: C4Spec.DeathPenalty hasLuckyProtection/deathNoPenaltyReason boolean model (level <= 4, Lucky skill 194 or context lucky flag).
- C4 authority: C4 client/public C4 > pre-cutover L2Solo JS reference
- Semantic owner: l2-cold-world-core (death); row owner: lead
- Public citations: `l2solo-js-death-experience`, `l2hub-c4-skill-194-lucky`, `lisvus-pc-death`, `mobius-player`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/DeathPenalty.lean`; status `proven`; theorems `C4Spec.Proofs.DeathPenalty.hasLuckyProtection_true_iff`, `C4Spec.Proofs.DeathPenalty.hasLuckyProtection_false_of_gt_four`, `C4Spec.Proofs.DeathPenalty.deathNoPenaltyReason_lucky_skill`, `C4Spec.Proofs.DeathPenalty.deathNoPenaltyReason_lucky_flag`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/death-no-penalty.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/death.rs::has_lucky_protection`, `crates/l2-cold-world-core/src/death.rs::death_no_penalty_reason`; runtime: `crates/l2-server/src/game_server/death.rs::on_player_died`, `crates/l2-server/src/game_server/death.rs::LUCKY_SKILL_ID`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Progression/DeathExperience.js`; symbols `hasLuckyProtection`, `noPenaltyReason`
- Data audit: Lucky skill 194 public C4 skill data and level-gate rule audited; Mobius level <= 9 recorded as divergence.
- Gap status: `closed` - Lucky 194 protection, the lucky context override and explicit no-penalty (including a custom reason) are implemented in the pure context and proved/vector-pinned; explicit no-penalty has no runtime caller yet. Mobius level <= 9 divergence recorded.
- Issue: none
- Cross domains: D5

##### `death.no_penalty_contexts` - Death EXP no-penalty contexts and priority order

- Rule mapping: registry rule `death.no_penalty_contexts`
- Area: Death, karma and PK loss
- In scope: yes
- Formula: priority: custom explicit reason (if non-empty) or explicit_no_penalty > arena/event/duel > lucky > pvp_zone > siege_participant
- Model: C4Spec.DeathPenalty DeathPenaltyContext/deathNoPenaltyReason priority model (explicit, arena, event, duel, lucky, pvp zone, siege, clan war, festival).
- C4 authority: C4 client/public C4 > pre-cutover L2Solo JS reference
- Semantic owner: l2-cold-world-core (death); row owner: lead
- Public citations: `l2hub-c4-skill-194-lucky`, `l2solo-js-death-experience`, `lisvus-pc-death`, `mobius-player`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/DeathPenalty.lean`; status `proven`; theorems `C4Spec.Proofs.DeathPenalty.deathNoPenaltyReason_explicit`, `C4Spec.Proofs.DeathPenalty.deathNoPenaltyReason_explicit_custom`, `C4Spec.Proofs.DeathPenalty.deathNoPenaltyReason_explicit_empty`, `C4Spec.Proofs.DeathPenalty.deathNoPenaltyReason_arena`, `C4Spec.Proofs.DeathPenalty.deathNoPenaltyReason_lucky_flag`, `C4Spec.Proofs.DeathPenalty.deathNoPenaltyReason_lucky_skill`, `C4Spec.Proofs.DeathPenalty.deathNoPenaltyReason_pvp_zone`, `C4Spec.Proofs.DeathPenalty.deathNoPenaltyReason_siege`, `C4Spec.Proofs.DeathPenalty.deathNoPenaltyReason_none_of_clear`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/death-no-penalty.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/death.rs::death_no_penalty_reason`; runtime: `crates/l2-server/src/game_server/death.rs::on_player_died`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Progression/DeathExperience.js`; symbols `noPenaltyReason`
- Data audit: No data table; context flag priority audited against pre-cutover JS and gap-report G-03/G-04.
- Gap status: `partial` - G-04 fixed: DeathPenaltyContext models a custom explicit reason and C4Spec proves the fallback/custom cases. G-03 partial: runtime wires killer_playable (owner-resolved, summons/pets included), siege_zone/siege_participant (active castle siege participant), clan_war (outgoing SimClan declaration; bot-sim only, player war requests rejected) and lucky_skill; arena/duel, pvp_zone, event, festival, killer_siege_npc, context lucky and explicit no-penalty callers remain unwired (issue 295).
- Issue: [#295](https://github.com/TON14/L2Solo/issues/295)
- Cross domains: D4, D5

##### `death.penalty_context_derivation` - Death penalty context derivation from runtime state

- Rule mapping: registry rule `death.penalty_context_derivation`
- Area: Death, karma and PK loss
- In scope: yes
- Formula: killer_playable = source in {player, owned_summon}; killer_siege_npc = source = siege_guard or explicit; clan_war = explicit || (killer_playable && victimClan > 0 && killerClan > 0 && outgoing); siegeZone = activeSiegeParticipant || explicitSiegeZone; siegeParticipant = activeSiegeParticipant || explicitSiegeParticipant; arena = victim arena/duel state; pkDropSuppressed = activeSiegeParticipant || arena
- Model: C4Spec.DeathPenalty predicates as the target context; the caller mapping is a pure Rust derivation helper fed by live siege/clan/source state.
- C4 authority: C4/Lisvus death guards (L2PcInstance.deathPenalty/doDie/onDieDropItem) > pre-cutover L2Solo JS (Die.js/ReceivedHit.js and helpers)
- Semantic owner: l2-cold-world-core (death) + l2-server death runtime; row owner: m2-2
- Public citations: `l2solo-js-arena-duel-service`, `l2solo-js-bot-pvp-threats`, `l2solo-js-castle-siege`, `l2solo-js-clan-war-rules`, `l2solo-js-clan-war-runtime`, `l2solo-js-death-experience`, `l2solo-js-die`, `l2solo-js-received-hit`, `l2solo-js-siege-runtime`, `lisvus-pc-death`, `mobius-player`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/death-context-derivation.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/death.rs::DeathSourceKind`, `crates/l2-cold-world-core/src/death.rs::DeathContextInputs`, `crates/l2-cold-world-core/src/death.rs::DerivedDeathContext`, `crates/l2-cold-world-core/src/death.rs::derive_death_penalty_context`; runtime: `crates/l2-server/src/game_server/death.rs::resolve_death_source`, `crates/l2-server/src/game_server/death.rs::clan_war_between`, `crates/l2-server/src/game_server/death.rs::derive_death_context_inputs`, `crates/l2-server/src/game_server/death.rs::on_player_died`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Actor/Generics/Die.js`, `src/GameServer/Actor/Generics/ReceivedHit.js`, `src/GameServer/Bot/AI/BotPvpThreats.js`, `src/GameServer/Siege/Runtime.js`, `src/GameServer/Siege/CastleSiege.js`, `src/GameServer/Clan/ClanWarRuntime.js`, `src/GameServer/Clan/ClanWarRules.js`, `src/GameServer/World/ArenaDuelService.js`, `src/GameServer/Progression/DeathExperience.js`; symbols `die`, `receivedHit`, `character`, `restartOptions`, `admitsCharacter`, `between`, `relation`, `duelForActor`, `noPenaltyReason`
- Data audit: No data table; source/clan/siege mapping audited against pre-cutover Die.js/ReceivedHit/BotPvpThreats/Siege Runtime/CastleSiege/ClanWarRuntime/ClanWarRules and Lisvus/Mobius death guards. Native wired models: active castle sieges (state.sim.living.sieges + active_siege_participant) and SimClan.at_war_with outgoing declarations. SimClan is reconstructed only from bot-led clans; player clan-war requests are rejected.
- Gap status: `partial` - Wired: summon/pet owner resolution for killer_playable/clan war, active siege participant -> siege_zone+siege_participant, outgoing clan war quartering, Lucky skill. The outgoing clan-war relation reads SimClan.at_war_with, which only holds bot-led simulated clans; player RequestStartPledgeWar/StopPledgeWar requests are rejected (on_clan_war_request), so live quartering is reachable only from bot-sim declarations (plus synthetic tests) until player clan wars exist. Unwired (no native model/caller): arena/duel, event, festival, PvP zone, killer_siege_npc (no NPC siegeType), explicit no-penalty/reason, context lucky. C4 killer==null PK-drop guard differs from pre-cutover JS and is recorded as a known divergence. Tracked in issue 295.
- Issue: [#295](https://github.com/TON14/L2Solo/issues/295)
- Cross domains: D4, D5

##### `death.karma_item_drop` - Karma PK item drop and death-context exemptions

- Rule mapping: registry rule `death.karma_item_drop`
- Area: Death, karma and PK loss
- In scope: yes
- Formula: allowed = karma > 0 && pk >= 5 && !siegeOrArena && !(pvpZone && killerPlayable) && !(clanWarEitherDirection && karma <= 0), where clanWarEitherDirection = killer.clan.isAtWarWith(victim.clan) OR victim.clan.isAtWarWith(killer.clan); dropChance = configured if finite in [0,1] else 0.7; itemChance = equipped ? (weapon ? 0.1 : 0.4) : 0.5; draw = rng() >= dropChance -> no drops, else per candidate rng() < itemChance until 10 drops
- Model: Deterministic PkDropPolicy/PkDeathDrop criteria (enablement, chances, eligibility, RNG draw order and death-context guards) pinned by oracle vectors and unit/runtime tests.
- C4 authority: C4/Lisvus onDieDropItem + Rates/PVP defaults > pre-cutover L2Solo JS (PkDropPolicy.js/PkDeathDrop.js/Die.js)
- Semantic owner: l2-cold-world-core (pk_drop) + l2-server death runtime; row owner: m2-2
- Public citations: `l2solo-js-c4-beginner-shots`, `l2solo-js-die`, `l2solo-js-pk-death-drop`, `l2solo-js-pk-drop-policy`, `lisvus-pc-death`, `lisvus-pvp-properties`, `lisvus-rates-properties`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/pk-item-drop.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/pk_drop.rs::PK_DROP_MIN_PK`, `crates/l2-cold-world-core/src/pk_drop.rs::PK_DROP_DEFAULT_CHANCE`, `crates/l2-cold-world-core/src/pk_drop.rs::PK_DROP_MAX_DROPS`, `crates/l2-cold-world-core/src/pk_drop.rs::pk_drop_enabled`, `crates/l2-cold-world-core/src/pk_drop.rs::PkDeathDropContext`, `crates/l2-cold-world-core/src/pk_drop.rs::pk_death_drop_allowed`, `crates/l2-cold-world-core/src/pk_drop.rs::pk_drop_configured_chance`, `crates/l2-cold-world-core/src/pk_drop.rs::pk_drop_item_chance`, `crates/l2-cold-world-core/src/pk_drop.rs::PkDropItemInfo`, `crates/l2-cold-world-core/src/pk_drop.rs::roll_pk_drop_plan`; runtime: `crates/l2-server/src/game_server/death.rs::apply_pk_death_drop`, `crates/l2-server/src/game_server/death.rs::on_player_died`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/PkDropPolicy.js`, `src/GameServer/Actor/Generics/PkDeathDrop.js`, `src/GameServer/Actor/Generics/Die.js`; symbols `MIN_PK`, `DROP_CHANCE`, `MAX_DROPS`, `dropChance`, `eligible`, `chance`, `enabled`, `rollPlan`, `drop`, `die`
- Data audit: Lisvus Rates.properties Karma*/Player* defaults and PVP.properties MinimumPKRequiredToDrop=5 audited against the public pinned files; item exclusion list compared with pre-cutover PkDropPolicy.js and the Lisvus non-droppable list (D1 R8 divergence recorded). Runtime eligibility hardcodes is_shadow/is_hero/is_newbie/pet_locked=false (pre-existing metadata limitation).
- Gap status: `partial` - Wired: karma/pk enablement, configurable drop chance, per-item chance classes, eligibility exclusions, 10-item limit and RNG draw order, active-siege PK-drop skip and C4 either-direction clan-war/PvP-zone guard criteria; pure policy cross-checked against PkDropPolicy.js and Die.js. Runtime item metadata hardcodes is_shadow/is_hero/is_newbie/pet_locked=false (pre-existing limitation). Unwired: arena/duel PK-drop skip (no arena model), PvP-zone guard (no PvP-zone model), GM/festival guards, configurable non-droppable lists/pet-lock taxonomy and the deferred C4 non-karma NPC-killer drop branch. Tracked in issue 295.
- Issue: [#295](https://github.com/TON14/L2Solo/issues/295)
- Cross domains: D5

##### `quest.reward_scaling` - Quest step EXP/SP scaling by quest rates, preset and expMul

- Rule mapping: registry rule `quest.reward_scaling`
- Area: Quest rewards and progression state
- In scope: yes
- Formula: preset multiplier x numberOr(questExpRate ?? questRewardRate, 1); exp = max(0, Math.round(stepExp * questExpRate * expMul)); sp = max(0, Math.round(stepSp * questSpRate))
- Model: C4Spec.Quest QuestRates/questEffectiveRates/scaledReward/questRewardExp/questRewardSp model; runtime f64 rates/expMul and rounding.
- C4 authority: C4 client/public C4 > pre-cutover L2Solo JS reference
- Semantic owner: l2-cold-world-core (rewards); row owner: lead
- Public citations: `l2solo-js-quest-step`, `l2solo-js-progression-rates`, `l2solo-js-experience-reward`, `l2solo-rust-quest-low-level`, `l2solo-rust-quest-second-prof`, `l2solo-rust-quest-forest-watch`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Quest.lean`; status `proven`; theorems `C4Spec.Proofs.Quest.questRewardExp_spec_of_nonneg`, `C4Spec.Proofs.Quest.questRewardSp_spec_of_nonneg`, `C4Spec.Proofs.Quest.questEffectiveRates_exp_override`, `C4Spec.Proofs.Quest.questEffectiveRates_exp_fallback`, `C4Spec.Proofs.Quest.questEffectiveRates_sp_override`, `C4Spec.Proofs.Quest.questEffectiveRates_sp_fallback`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/quest-reward-scaling.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/rewards.rs::quest_rates`, `crates/l2-cold-world-core/src/rewards.rs::quest_reward_experience`, `crates/l2-cold-world-core/src/rewards.rs::progression_preset_multiplier`; runtime: `crates/l2-server/src/game_server/quests.rs::apply_step_and_notify`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Quest/QuestStep.js`, `src/GameServer/ProgressionRates.js`; symbols `apply`, `buildProfile`
- Data audit: Representative quest reward rows Q303, Q213, Q1002, Q1003 audited against pinned pre-cutover JS commit.
- Gap status: `closed` - Valid preset rate composition matches; G-07 non-standard preset parser divergence documented as intentional.
- Issue: none
- Cross domains: D7

##### `resurrect.restore_percent` - Resurrection EXP restore percent with WIT scaling, base+20/100 cap and base floor

- Rule mapping: registry rule `resurrect.restore_percent`
- Area: Resurrection (single, mass, pet)
- In scope: yes
- Formula: scaled = base * ((100 + WITbonusPct(wit))/100); result = clamp(scaled, base, min(base+20, 100)); base in {0,100} unchanged
- Model: C4Spec.Resurrect resurrectRestorePct/resurrectCap/clampBetween rational model with base floor and min(base+20, 100) cap.
- C4 authority: C4 client/public C4 and L2J Lisvus Formula > Mobius (divergent cap) > pre-cutover L2Solo JS/native (missing floor)
- Semantic owner: l2-c4-rules-core (resurrect); row owner: lead
- Public citations: `lisvus-formulas-resurrect`, `lisvus-basestats-xml`, `mobius-formulas`, `l2hub-c4-skill-1016-resurrection`, `l2solo-js-formulas`, `l2solo-js-c4-rules-native`, `l2solo-js-c4-skill-effects`, `l2solo-rust-c4-rules-core`, `lisvus-skills-xml-1000-1099`, `lisvus-skills-xml-1200-1299`, `l2solo-js-active-skills-data`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Resurrect.lean`; status `proven`; theorems `C4Spec.Proofs.Resurrect.resurrectRestorePct_bounds`, `C4Spec.Proofs.Resurrect.resurrectRestorePct_between`, `C4Spec.Proofs.Resurrect.resurrectRestorePct_le_base_add_twenty`, `C4Spec.Proofs.Resurrect.resurrectRestorePct_mono_wit`, `C4Spec.Proofs.Resurrect.resurrectRestorePct_zero_base`, `C4Spec.Proofs.Resurrect.resurrectRestorePct_hundred_base`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/resurrect-restore.json`
- Rust implementation: pureCore: `crates/l2-c4-rules-core/src/lib.rs::calc_resurrect_restore_pct`, `crates/l2-c4-rules-core/src/lib.rs::base_stat_mod`; runtime: `crates/l2-server/src/game_server/skills.rs::begin_skill_cast`, `crates/l2-server/src/game_server/skills.rs::apply_resurrection_skill`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Formulas.js`, `src/GameServer/C4RulesNative.js`, `src/GameServer/Skills/C4SkillEffects.js`; symbols `calcResurrectRestorePercent`, `calcResurrectRestorePct`
- Data audit: Lisvus skill XML 1000-1099 (1016 levels 1..9 power 0/20/30/40/50/55/60/65/70) and 1200-1299 (1254 levels 1..6 power 0/20/30/40/50/55), pre-cutover data/Skills/Active/active.json and the WIT base-stat bonus table audited; exact-rational cross-check over all WIT 1..99 x base powers 0/20/30/40/50/55/60/65/70/100 in resurrect-restore.json; skill scope and base table in resurrect-mass-pet.json.
- Gap status: `partial` - G-01 base floor fixed in PR #434 (commit 0a5f4a7e1). M2-3 adds resurrect.skill_recovery (base table + WIT scope), resurrect.mass, resurrect.pet, resurrect.death_restoration and resurrect.entitlement_lifecycle. Mass 1254 and pet 2179 remain explicitly rejected in the hot runtime (G-08, issue 295); scrolls 2014/2049/2062 are single-target raw-power casts (0/100/100).
- Issue: [#295](https://github.com/TON14/L2Solo/issues/295)
- Cross domains: D3

##### `resurrect.skill_recovery` - Resurrection skill base-power table and WIT-scaling scope

- Rule mapping: registry rule `resurrect.skill_recovery`
- Area: Resurrection (single, mass, pet)
- In scope: yes
- Formula: basePower = table[skillId][level]; witScoped = skillId in {1016, 1254}; recoveryPercent = witScoped ? clamp(basePower * witMod, basePower, min(basePower+20, 100)) : basePower
- Model: C4Spec.Resurrect witScopedSkill/skillRecoveryPct scope over resurrectRestorePct; base-power table lookup is data and tested-only.
- C4 authority: C4 public skill data/Lisvus skill XML > pre-cutover L2Solo JS (C4SkillEffects scope, Backpack raw scroll power) and data/Skills/Active/active.json
- Semantic owner: l2-cold-world-core (resurrect) + l2-c4-rules-core (resurrect formula); row owner: m2-3-resurrect
- Public citations: `l2solo-js-active-skills-data`, `l2solo-js-backpack`, `l2solo-js-c4-rules-native`, `l2solo-js-c4-skill-effects`, `l2solo-js-formulas`, `lisvus-basestats-xml`, `lisvus-formulas-resurrect`, `lisvus-skills-xml-1000-1099`, `lisvus-skills-xml-1200-1299`, `lisvus-skills-xml-2000-2099`, `lisvus-skills-xml-2100-2199`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Resurrect.lean`; status `proven`; theorems `C4Spec.Proofs.Resurrect.witScopedSkill_1016`, `C4Spec.Proofs.Resurrect.witScopedSkill_1254`, `C4Spec.Proofs.Resurrect.witScopedSkill_2014`, `C4Spec.Proofs.Resurrect.witScopedSkill_2049`, `C4Spec.Proofs.Resurrect.witScopedSkill_2062`, `C4Spec.Proofs.Resurrect.witScopedSkill_2179`, `C4Spec.Proofs.Resurrect.skillRecoveryPct_1016`, `C4Spec.Proofs.Resurrect.skillRecoveryPct_1254`, `C4Spec.Proofs.Resurrect.skillRecoveryPct_raw_scrolls`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/resurrect-mass-pet.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/resurrect.rs::resurrect_skill_uses_wit`, `crates/l2-cold-world-core/src/resurrect.rs::resurrect_base_power`, `crates/l2-cold-world-core/src/resurrect.rs::resurrect_recovery_percent`; runtime: `crates/l2-server/src/game_server/skills.rs::is_supported_resurrect_skill`, `crates/l2-server/src/game_server/skills.rs::begin_skill_cast`, `crates/l2-server/src/game_server/skills.rs::apply_resurrection_skill`, `crates/l2-server/src/game_server/skills.rs::should_consume_skill_items`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Skills/C4SkillEffects.js`, `src/GameServer/Actor/Backpack.js`, `data/Skills/Active/active.json`; symbols `applyResurrection`, `useResurrectionItem`, `useSkillItem`
- Data audit: Base powers audited from Lisvus skill XML 1000-1099/1200-1299/2000-2099/2100-2199 and pre-cutover data/Skills/Active/active.json; scroll item consume ids 737/3936/3959/6387 from Lisvus XML and L2Solo item-skill data.
- Gap status: `partial` - Base table and WIT scope are covered by the pure helper and vectors; runtime resolves 1016/scrolls and explicitly rejects 1254/2179 (G-08, issue 295). Scroll reagent consumption is wired for resurrect casts in this branch; non-player corpse_player targets (dead NPC/summon, disconnected actors) are rejected before cast start and landing re-validates the player session before consuming the scroll, so no reagent is spent on a no-op revive. The generic UseItem scroll-item cast path remains a tracked gap (issue 295).
- Issue: [#295](https://github.com/TON14/L2Solo/issues/295)
- Cross domains: D3

##### `resurrect.mass` - Mass Resurrection (1254) corpse-ally target selection and per-target restore

- Rule mapping: registry rule `resurrect.mass`
- Area: Resurrection (single, mass, pet)
- In scope: yes
- Formula: targets = [p in candidates | p.id != caster.id && p.dead && ((caster.clanId > 0 && p.clanId = caster.clanId) || (caster.allyId > 0 && p.allyId = caster.allyId)) && (radius <= 0 || distance2d(caster, p) <= radius)]; per target: recoveryPercent = calc_resurrect_restore_pct(basePower(1254, level), casterWit); restore = death_restoration(expLost, expBefore, currentExp, recoveryPercent)
- Model: C4Spec.Resurrect massResurrectEligible predicate over caster/candidate views (dead, same clan/alliance id > 0, radius, self excluded) plus resurrectRestorePct/deathRestoredExp composition.
- C4 authority: C4 public skill data/Lisvus skill XML 1254 > pre-cutover L2Solo JS target expansion and restore
- Semantic owner: l2-cold-world-core (resurrect mass selection) + l2-server skills resurrection paths; row owner: m2-3-resurrect
- Public citations: `l2solo-js-attack`, `l2solo-js-backpack`, `l2solo-js-c4-skill-effects`, `l2solo-js-death-experience`, `l2solo-js-revive`, `l2solo-js-skill-exec`, `lisvus-formulas-resurrect`, `lisvus-skills-xml-1200-1299`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Resurrect.lean`; status `proven`; theorems `C4Spec.Proofs.Resurrect.massResurrectEligible_not_self`, `C4Spec.Proofs.Resurrect.massResurrectEligible_dead`, `C4Spec.Proofs.Resurrect.massResurrectEligible_clan_or_ally`, `C4Spec.Proofs.Resurrect.massResurrectEligible_within_radius`, `C4Spec.Proofs.Resurrect.massResurrectEligible_of_same_clan`, `C4Spec.Proofs.Resurrect.massResurrectEligible_of_same_ally`, `C4Spec.Proofs.Resurrect.massResurrectEligible_not_alive`, `C4Spec.Proofs.Resurrect.massResurrectEligible_out_of_range`, `C4Spec.Proofs.Resurrect.massResurrectEligible_self_excluded`, `C4Spec.Proofs.Resurrect.massResurrectEligible_no_clan_no_ally`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/resurrect-mass-pet.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/resurrect.rs::is_mass_resurrect_target`, `crates/l2-cold-world-core/src/resurrect.rs::mass_resurrect_targets`, `crates/l2-cold-world-core/src/resurrect.rs::resurrect_recovery_percent`, `crates/l2-cold-world-core/src/resurrect.rs::death_restoration`; runtime: `crates/l2-server/src/game_server/skills.rs::is_supported_resurrect_skill`, `crates/l2-server/src/game_server/skills.rs::handle_skill_use_request`, `crates/l2-server/src/game_server/skills.rs::apply_resurrection_skill`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Actor/Attack.js`, `src/GameServer/Actor/Generics/SkillExec.js`, `src/GameServer/Skills/C4SkillEffects.js`, `src/GameServer/Actor/Backpack.js`, `src/GameServer/Progression/DeathExperience.js`, `src/GameServer/Actor/Generics/Revive.js`; symbols `resolveSkillTargets`, `startCast`, `applyResurrection`, `useResurrectionItem`, `calculateRestoration`, `revive`
- Data audit: 1254 base powers 0/20/30/40/50/55 (levels 1..6), TARGET_CORPSE_ALLY and skillRadius 900 audited from Lisvus 1200-1299.xml and pre-cutover data/Skills/Active/active.json; radius is 2-D in Attack.distance2d.
- Gap status: `open` - Pure target selection and per-target restore are covered by vectors/tests; runtime 1254 remains explicitly rejected (G-08, issue 295) because the multi-target cast flow is not wired. Player clan/ally data exists; pet domain does not.
- Issue: [#295](https://github.com/TON14/L2Solo/issues/295)
- Cross domains: D3

##### `resurrect.pet` - Pet resurrection (2179) revive lost-EXP restore and pet level recompute

- Rule mapping: registry rule `resurrect.pet`
- Area: Resurrection (single, mass, pet)
- In scope: yes
- Formula: recovery = PetRules.clamp(power, 0, 100) (non-finite -> 0); restoredExp = round(lostExp * recovery / 100); expAfter = exp + restoredExp; level = max{level <= 80 : petStats[npcId][level].exp <= expAfter}
- Model: C4Spec.Resurrect petReviveRestoredExp = roundHalfUpClamped(lostExp * clamp(recovery,0,100) / 100); pet level scan and data table are tested-only.
- C4 authority: C4 public skill 2179/Lisvus L2PetInstance and skill XML > pre-cutover L2Solo pet revive JS and pet stats data
- Semantic owner: l2-cold-world-core (resurrect pet formula) + l2-server skills resurrection paths; row owner: m2-3-resurrect
- Public citations: `l2solo-js-active-skills-data`, `l2solo-js-backpack`, `l2solo-js-c4-skill-effects`, `l2solo-js-pet-rules`, `l2solo-js-pet-runtime`, `l2solo-js-pet-stats-data`, `l2solo-js-summon-control`, `lisvus-pet-instance`, `lisvus-skills-xml-2100-2199`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Resurrect.lean`; status `proven`; theorems `C4Spec.Proofs.Resurrect.clampRestorePercent_eq_of_between`, `C4Spec.Proofs.Resurrect.clampRestorePercent_nonneg`, `C4Spec.Proofs.Resurrect.clampRestorePercent_le_hundred`, `C4Spec.Proofs.Resurrect.clampRestorePercent_of_le_zero`, `C4Spec.Proofs.Resurrect.clampRestorePercent_of_ge_hundred`, `C4Spec.Proofs.Resurrect.clampRestorePercent_mono`, `C4Spec.Proofs.Resurrect.petReviveRestoredExp_of_le_zero`, `C4Spec.Proofs.Resurrect.petReviveRestoredExp_of_ge_hundred`, `C4Spec.Proofs.Resurrect.petReviveRestoredExp_le_lost`, `C4Spec.Proofs.Resurrect.petReviveRestoredExp_half_tie`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/resurrect-mass-pet.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/resurrect.rs::resurrect_skill_uses_wit`, `crates/l2-cold-world-core/src/resurrect.rs::resurrect_base_power`, `crates/l2-cold-world-core/src/resurrect.rs::pet_revive_restored_exp`; runtime: `crates/l2-server/src/game_server/skills.rs::is_supported_resurrect_skill`, `crates/l2-server/src/game_server/skills.rs::handle_skill_use_request`, `crates/l2-server/src/game_server/skills.rs::apply_resurrection_skill`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Pets/PetRuntime.js`, `src/GameServer/Pets/PetRules.js`, `src/GameServer/Npc/SummonControl.js`, `src/GameServer/Actor/Backpack.js`, `src/GameServer/Skills/C4SkillEffects.js`, `data/Pets/c4-stats.json`, `data/Skills/Active/active.json`; symbols `revive`, `die`, `levelFor`, `clamp`, `revivePet`, `useResurrectionItem`, `applyResurrection`
- Data audit: Pet stats/EXP rows audited from pinned data/Pets/c4-stats.json (972 rows, npcId 12077/12780 vectors) and skill 2179 power 100 / item 6387 from Lisvus 2100-2199.xml and pre-cutover active.json; non-finite recovery (NaN/Infinity/-Infinity) maps to 0 via PetRules.clamp and is pinned by vectors and unit tests.
- Gap status: `open` - The native server has no hot pet domain (client pet requests have no native domain yet), so 2179 remains explicitly rejected with ActionFailed (G-08, issue 295). The pure revive restore formula and pet level recompute are covered by vectors/tests; item 6387 and pet packets/persistence remain follow-up work.
- Issue: [#295](https://github.com/TON14/L2Solo/issues/295)
- Cross domains: D3

##### `resurrect.death_restoration` - Death EXP restoration formula and caps on resurrection

- Rule mapping: registry rule `resurrect.death_restoration`
- Area: Resurrection (single, mass, pet)
- In scope: yes
- Formula: percent = clamp(restorePercent, 0, 100); credit = min(expLost, round(expLost * percent / 100)); total = min(expBeforeDeath, currentExp + credit); applied = max(0, total - currentExp); level = levelForExperience(total, currentLevel, effectiveCap); respawnHp = max(1, round(maxHp * 0.7))
- Model: C4Spec.Resurrect clampRestorePercent/deathRestoreCredit/deathRestoreTotal/deathRestoredExp with exact round-half-up; level resolution via C4Spec Progression.
- C4 authority: C4/Lisvus revive restore (70% HP, restoreExp) > pre-cutover L2Solo DeathExperience/Database/Revive
- Semantic owner: l2-cold-world-core (death restoration) + l2-server persistence/death/skills; row owner: m2-3-resurrect
- Public citations: `l2solo-js-c4-rules-native`, `l2solo-js-database`, `l2solo-js-death-experience`, `l2solo-js-experience-data`, `l2solo-js-formulas`, `l2solo-js-progression-cap`, `l2solo-js-revive`, `lisvus-experience`, `lisvus-pc-death`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Resurrect.lean`; status `proven`; theorems `C4Spec.Proofs.Resurrect.deathRestoreCredit_zero_percent`, `C4Spec.Proofs.Resurrect.deathRestoreCredit_of_ge_hundred`, `C4Spec.Proofs.Resurrect.deathRestoreCredit_le_expLost`, `C4Spec.Proofs.Resurrect.deathRestoreCredit_mono_percent`, `C4Spec.Proofs.Resurrect.deathRestoreTotal_le_expBefore`, `C4Spec.Proofs.Resurrect.deathRestoredExp_le_expLost`, `C4Spec.Proofs.Resurrect.deathRestoredExp_le_room`, `C4Spec.Proofs.Resurrect.deathRestoredExp_zero_percent`, `C4Spec.Proofs.Resurrect.deathRestoredExp_percent_le_zero`, `C4Spec.Proofs.Resurrect.deathRestoredExp_ge_hundred`, `C4Spec.Proofs.Resurrect.deathRestoredExp_full_percent`, `C4Spec.Proofs.Resurrect.deathRestoredExp_40_percent`, `C4Spec.Proofs.Resurrect.deathRestoredExp_half_tie`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/resurrect-death-restoration.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/resurrect.rs::death_restoration`, `crates/l2-cold-world-core/src/resurrect.rs::clamp_resurrection_percent`, `crates/l2-cold-world-core/src/resurrect.rs::respawn_hp`; runtime: `crates/l2-server/src/persistence.rs::restore_character_death_experience`, `crates/l2-server/src/game_server/death.rs::restore_on_resurrection`, `crates/l2-server/src/game_server/skills.rs::apply_resurrection_skill`, `crates/l2-server/src/game_server/interaction.rs::on_restart_point`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Progression/DeathExperience.js`, `src/Database.js`, `src/GameServer/Actor/Generics/Revive.js`, `src/GameServer/Progression/ProgressionCap.js`, `src/GameServer/Formulas.js`; symbols `calculateRestoration`, `restoreFromResurrection`, `restoreCharacterDeathExperience`, `revive`, `levelForExperience`, `respawnHp`
- Data audit: C4 experience table 1..78 used for level resolution boundaries; 70% respawn HP from C4/Lisvus RespawnRestoreHPMultiplier; no skill data table beyond scroll power 0/100/100 in resurrect.skill_recovery.
- Gap status: `partial` - Single-target 1016/scroll restoration is wired and tested through persistence and the real request path; mass 1254 and pet 2179 restoration remain unwired (issue 295). The DB outcome restored_exp is the credited amount and total_exp-exp is the applied delta; both are pinned. Over-cap characters resolve level through levelForExperience as in JS.
- Issue: [#295](https://github.com/TON14/L2Solo/issues/295)
- Cross domains: D3

##### `resurrect.entitlement_lifecycle` - character_death_experience pending entitlement lifecycle

- Rule mapping: registry rule `resurrect.entitlement_lifecycle`
- Area: Resurrection (single, mass, pet)
- In scope: yes
- Formula: death: if !eligible -> clear pending (reason); else if pending && expAfterDeath == characterExp -> duplicate no-op; else pending row with expAfterDeath = expBeforeDeath - expLost. resurrect: if pending -> credit/total/applied, pending=0, reason=resurrection; else no-op. restart/invalidate: if pending -> pending=0, reason, no EXP.
- Model: C4Spec.Resurrect Entitlement with pending flag, entitlementRestore (single-use) and entitlementClear; deathRestoredExp composition.
- C4 authority: pre-cutover L2Solo character_death_experience lifecycle and Revive semantics > Lisvus _expBeforeDeath/restoreExp single-use model
- Semantic owner: l2-server persistence + death/resurrection runtime; row owner: m2-3-resurrect
- Public citations: `l2solo-js-database`, `l2solo-js-death-experience`, `l2solo-js-progression-cap`, `l2solo-js-revive`, `lisvus-pc-death`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Resurrect.lean`; status `proven`; theorems `C4Spec.Proofs.Resurrect.entitlementRestore_pending`, `C4Spec.Proofs.Resurrect.entitlementRestore_not_pending`, `C4Spec.Proofs.Resurrect.entitlementRestore_result_not_pending`, `C4Spec.Proofs.Resurrect.entitlementRestore_once`, `C4Spec.Proofs.Resurrect.entitlementRestore_restored_le_lost`, `C4Spec.Proofs.Resurrect.entitlementClear_pending`, `C4Spec.Proofs.Resurrect.entitlementRestore_after_clear`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/resurrect-death-restoration.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/resurrect.rs::DeathEntitlement`, `crates/l2-cold-world-core/src/resurrect.rs::DeathEntitlement::pending`, `crates/l2-cold-world-core/src/resurrect.rs::DeathEntitlement::is_duplicate`, `crates/l2-cold-world-core/src/resurrect.rs::DeathEntitlement::clear`, `crates/l2-cold-world-core/src/resurrect.rs::DeathEntitlement::restore`; runtime: `crates/l2-server/src/persistence.rs::apply_death_experience`, `crates/l2-server/src/persistence.rs::restore_character_death_experience`, `crates/l2-server/src/persistence.rs::clear_character_death_experience`, `crates/l2-server/src/persistence.rs::fetch_character_death_experience`, `crates/l2-server/src/game_server/death.rs::on_player_died`, `crates/l2-server/src/game_server/death.rs::clear_pending_restoration_on_restart`, `crates/l2-server/src/game_server/death.rs::restore_on_resurrection`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Progression/DeathExperience.js`, `src/Database.js`, `src/GameServer/Actor/Generics/Revive.js`; symbols `applyDeathPenalty`, `restoreFromResurrection`, `clearPendingRestoration`, `applyCharacterDeathExperience`, `restoreCharacterDeathExperience`, `clearCharacterDeathExperience`, `fetchCharacterDeathExperience`, `revive`
- Data audit: No data table; state machine audited against pre-cutover JS DeathExperience/Database/Revive and Lisvus restoreExp single-use semantics.
- Gap status: `partial` - Pending row create/consume/clear/duplicate/relogin behavior is implemented and tested at the persistence layer; RestartPoint 1/2/3 and Die restart flags are absent, G-04 custom no-penalty reason is not representable, and resurrection packet timing differs from JS (issue 295).
- Issue: [#295](https://github.com/TON14/L2Solo/issues/295)
- Cross domains: D3

##### `exp.experience_table` - C4 experience thresholds 1..78 across references

- Rule mapping: registry rule `exp.experience_table`
- Area: Experience table 1-78
- In scope: yes
- Formula: threshold(level) defines cumulative EXP at that level; level interval = threshold(level+1) - threshold(level)
- Model: l2-progression-lean levelForExperience/resolve_exp_progression and C4Refinement/Progression.lean refinement; threshold values compared as reference data for levels 1..78.
- C4 authority: C4 client/public C4 > public C4 reference emulators
- Semantic owner: l2-world-data + l2-progression-lean; row owner: lead
- Public citations: `l2solo-js-experience-data`, `lisvus-experience`, `mobius-experience-xml`
- Lean: module `crates/l2-progression-lean/ProgressionLean/Proofs.lean`; status `proven-component`; theorems `ProgressionLean.Proofs.level_for_experience_spec`, `ProgressionLean.Proofs.resolve_exp_progression_spec`
- Refinement: status `proven`; module `crates/l2-c4-refinement-lean/C4Refinement/Progression.lean`; theorems `C4Refinement.Progression.effective_level_cap_refines`, `C4Refinement.Progression.clamp_level_refines`, `C4Refinement.Progression.maximum_allowed_experience_refines`, `C4Refinement.Progression.apply_exp_award_refines`, `C4Refinement.Progression.level_for_experience_refines`
- Oracle vectors: `oracle-vectors/exp-table-comparison.json`
- Rust implementation: pureCore: `crates/l2-world-data/src/lib.rs::ExperienceTable`; runtime: `crates/l2-cold-world-core/src/death.rs::death_level_interval`, `crates/l2-progression-verified/src/lib.rs::resolve_exp_progression`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `data/Templates/Experience/experience.json`; symbols `experience`
- Data audit: data/Templates/Experience/experience.json thresholds 1..78 compared against Lisvus and Mobius C4 tables; all 78 levels match.
- Gap status: `closed` - 78/78 levels match Lisvus and Mobius C4 tables; level resolution and award capping refined in C4Refinement/Progression.lean.
- Issue: none
- Cross domains: D8

##### `progression.max_level` - C4 level cap, content cap and maximum allowed experience

- Rule mapping: registry rule `progression.max_level`
- Area: Level cap, max-level and award clamping
- In scope: yes
- Formula: effectiveCap = min(maxLevel, contentCap); maxAllowedExp = thresholds[effectiveCap] - 1; clampLevel = max(1, min(level, effectiveCap))
- Model: C4Spec.Progression c4MaxLevel/effectiveLevelCap/clampLevel/maximumAllowedExperience, refined by C4Refinement.Progression and matched by ProgressionLean extracted proofs.
- C4 authority: C4 client/public C4 experience table and level cap > public C4 reference emulators > pre-cutover L2Solo JS reference
- Semantic owner: l2-progression-verified (cap and level helpers); row owner: m2-d1
- Public citations: `l2solo-js-database`, `l2solo-js-experience-data`, `l2solo-js-experience-reward`, `l2solo-js-progression-cap`, `lisvus-experience`, `lisvus-playablestat`, `mobius-experience-xml`, `mobius-player`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Progression.lean`; status `proven`; theorems `C4Spec.Proofs.Progression.c4MaxLevel_eq`, `C4Spec.Proofs.Progression.effectiveLevelCap_c4`, `C4Spec.Proofs.Progression.effectiveLevelCap_le_left`, `C4Spec.Proofs.Progression.effectiveLevelCap_le_right`, `C4Spec.Proofs.Progression.clampLevel_spec`, `C4Spec.Proofs.Progression.maximumAllowedExperience_le`, `C4Spec.Proofs.Progression.maximumAllowedExperience_valid`
- Refinement: status `proven`; module `crates/l2-c4-refinement-lean/C4Refinement/Progression.lean`; theorems `C4Refinement.Progression.effective_level_cap_refines`, `C4Refinement.Progression.clamp_level_refines`, `C4Refinement.Progression.maximum_allowed_experience_refines`
- Oracle vectors: `oracle-vectors/progression-cap.json`
- Rust implementation: pureCore: `crates/l2-progression-verified/src/lib.rs::effective_level_cap`, `crates/l2-progression-verified/src/lib.rs::clamp_level`, `crates/l2-progression-verified/src/lib.rs::maximum_allowed_experience`; runtime: `crates/l2-server/src/config.rs::build_server_config`, `crates/l2-server/src/game_server/simulation.rs::effective_max_level`, `crates/l2-server/src/game_server/progression.rs::grant_kill_experience`, `crates/l2-server/src/config.rs::ServerConfig::effective_max_level`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Progression/ProgressionCap.js`, `data/Templates/Experience/experience.json`; symbols `C4_MAX_LEVEL`, `validate`, `effectiveLevelCap`, `clampLevel`, `maximumAllowedExperience`
- Data audit: Experience table 1..78 compared against Lisvus and Mobius C4 (exp-table-comparison.json); cap boundaries derive from thresholds[C]; contentCap and admin set-level are L2Solo tooling extensions.
- Gap status: `closed` - Cap/award/level-resolution models proven and refined; config/admin validation is tested-only in config.rs and admin tests, and runtime effective_max_level inline min is not yet wired to the verified helper. Over-cap runtime policy is tracked separately in progression.overcap_policy.
- Issue: none
- Cross domains: D8

##### `progression.exp_cap_award` - EXP award clamp and accepted/discarded accounting

- Rule mapping: registry rule `progression.exp_cap_award`
- Area: Level cap, max-level and award clamping
- In scope: yes
- Formula: total = min(current + requested, thresholds[cap] - 1); accepted = max(0, total - min(current, total)); discarded = max(0, requested - accepted)
- Model: C4Spec.Progression ExpAward/applyAward/clampTotalExperience with conservation bounds, refined by C4Refinement.Progression.apply_exp_award_refines and matched by ProgressionLean apply_exp_award_spec.
- C4 authority: C4 client/public C4 experience table and cap > public C4 reference emulators > pre-cutover L2Solo JS reference
- Semantic owner: l2-progression-verified (award clamp); row owner: m2-d1
- Public citations: `l2solo-js-database`, `l2solo-js-experience-data`, `l2solo-js-experience-reward`, `l2solo-js-progression-cap`, `lisvus-experience`, `lisvus-playablestat`, `mobius-experience-xml`, `mobius-player`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Progression.lean`; status `proven`; theorems `C4Spec.Proofs.Progression.applyAward_requested`, `C4Spec.Proofs.Progression.applyAward_total_eq_min`, `C4Spec.Proofs.Progression.applyAward_conservation`, `C4Spec.Proofs.Progression.applyAward_accepted_le_requested`, `C4Spec.Proofs.Progression.applyAward_total_le_max`, `C4Spec.Proofs.Progression.applyAward_total_le_sum`, `C4Spec.Proofs.Progression.applyAward_clamps_over_cap`, `C4Spec.Proofs.Progression.applyAward_zero_request`
- Refinement: status `proven`; module `crates/l2-c4-refinement-lean/C4Refinement/Progression.lean`; theorems `C4Refinement.Progression.apply_exp_award_refines`
- Oracle vectors: `oracle-vectors/progression-cap.json`
- Rust implementation: pureCore: `crates/l2-progression-verified/src/lib.rs::clamp_total_experience`, `crates/l2-progression-verified/src/lib.rs::apply_exp_award`; runtime: `crates/l2-server/src/game_server/progression.rs::grant_kill_experience`, `crates/l2-server/src/game_server/party_rewards.rs::grant_party_kill_experience`, `crates/l2-server/src/persistence.rs::apply_quest_step`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Progression/ProgressionCap.js`, `src/GameServer/Actor/Generics/ExperienceReward.js`, `src/Database.js`; symbols `applyAward`, `clampTotalExperience`, `experienceReward`, `applyQuestStep`
- Data audit: Cap boundaries computed from the C4 table audited in exp-table-comparison.json; no separate data table.
- Gap status: `closed` - Award clamp and accepted/discarded accounting match pre-cutover JS for valid inputs; over-cap preservation is a documented native extension in progression.overcap_policy; negative/NaN and u64 overflow edges are tested-only.
- Issue: none
- Cross domains: D8

##### `progression.level_resolution` - Level resolution from total EXP with cap and fallback

- Rule mapping: registry rule `progression.level_resolution`
- Area: Level cap, max-level and award clamping
- In scope: yes
- Formula: value = min(max(0, totalExp), thresholds[cap] - 1); level = max{ l in 1..cap : thresholds[l-1] <= value }, else clamp(fallback, 1, cap)
- Model: C4Spec.Progression scanFrom/levelForExperience with bounds, spec, cap-clamp and monotonicity proofs; refined by C4Refinement.Progression.level_for_experience_refines and matched by ProgressionLean level_for_experience_spec/monotone.
- C4 authority: C4 client/public C4 experience table and cap > public C4 reference emulators > pre-cutover L2Solo JS reference
- Semantic owner: l2-progression-verified (level resolution); row owner: m2-d1
- Public citations: `l2solo-js-database`, `l2solo-js-experience-data`, `l2solo-js-experience-reward`, `l2solo-js-progression-cap`, `lisvus-experience`, `lisvus-playablestat`, `mobius-experience-xml`, `mobius-player`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Progression.lean`; status `proven`; theorems `C4Spec.Proofs.Progression.levelForExperience_bounds`, `C4Spec.Proofs.Progression.levelForExperience_spec`, `C4Spec.Proofs.Progression.levelForExperience_cap_clamp`, `C4Spec.Proofs.Progression.levelForExperience_monotone`
- Refinement: status `proven`; module `crates/l2-c4-refinement-lean/C4Refinement/Progression.lean`; theorems `C4Refinement.Progression.level_for_experience_refines`
- Oracle vectors: `oracle-vectors/progression-cap.json`
- Rust implementation: pureCore: `crates/l2-progression-verified/src/lib.rs::level_for_experience`, `crates/l2-progression-verified/src/lib.rs::resolve_exp_progression`; runtime: `crates/l2-server/src/game_server/progression.rs::grant_kill_experience`, `crates/l2-server/src/persistence.rs::apply_quest_step`, `crates/l2-server/src/persistence.rs::restore_character_death_experience`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Progression/ProgressionCap.js`, `src/GameServer/Actor/Generics/ExperienceReward.js`; symbols `levelForExperience`, `resolveLevel`
- Data audit: Thresholds 1..78 audited in exp-table-comparison.json; sparse fallback table is synthetic vector-only data.
- Gap status: `closed` - Level resolution matches pre-cutover JS for canonical C4 and sparse-table vectors; invalid/short table and non-finite inputs are tested-only; no runtime gap.
- Issue: none
- Cross domains: D8

##### `progression.overcap_policy` - Over-cap character award policy (documented L2Solo extension)

- Rule mapping: registry rule `progression.overcap_policy`
- Area: Level cap, max-level and award clamping
- In scope: yes
- Formula: native award overlay: totalExp = max(currentExp, applyAward.totalExp); level = max(currentLevel, levelForExperience(totalExp, currentLevel, cap)); JS kill/quest reference clamps EXP (kill also lowers over-cap level)
- Model: No Lean model: policy overlay totalExp = max(currentExp, clampedTotal), level = max(currentLevel, resolvedLevel) over C4Spec.Progression primitives; pinned by oracle vectors and Rust tests.
- C4 authority: L2Solo staged-progression extension; pre-cutover L2Solo JS is the parity reference; C4 max level 78 is handled by progression.max_level
- Semantic owner: l2-server progression/party/persistence award overlays; row owner: m2-d1
- Public citations: `l2solo-js-database`, `l2solo-js-death-experience`, `l2solo-js-experience-data`, `l2solo-js-experience-reward`, `l2solo-js-progression-cap`, `lisvus-experience`, `lisvus-playablestat`, `mobius-experience-xml`, `mobius-player`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/progression-cap.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/progression.rs::grant_kill_experience`, `crates/l2-server/src/game_server/party_rewards.rs::grant_party_kill_experience`, `crates/l2-server/src/persistence.rs::apply_quest_step`, `crates/l2-server/src/game_server/death.rs::on_player_died`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Actor/Generics/ExperienceReward.js`, `src/GameServer/Progression/ProgressionCap.js`, `src/Database.js`; symbols `experienceReward`, `applyAward`, `applyQuestStep`
- Data audit: C4 experience table used for cap boundaries; contentCap is L2Solo tooling configuration, not C4 data.
- Gap status: `partial` - Native kill/party/quest awards preserve over-cap level and EXP (tests in combat.rs, persistence.rs and quests.rs); death penalty level resolution preserves level, but resurrection restoration resolves through levelForExperience and can lower an over-cap level. No Lean model for the overlay; vectors pin reference vs native semantics.
- Issue: none
- Cross domains: D8

##### `rates.progression_profile` - Progression rate profile composition (preset x per-path rates)

- Rule mapping: registry rule `rates.progression_profile`
- Area: Event, rate and preset scaling
- In scope: yes
- Formula: exp = numberOr(expRate,1)*preset; sp = numberOr(spRate ?? expRate,1)*preset; adena/drop/spoil/questReward/questAdena/questExp/questSp scaled by preset; epicDrop independent; questDrop = 1
- Model: No Lean model: full rate profile composition (preset x per-path rate with numberOr/nullish fallbacks); pinned by rates-profile.json vectors from ProgressionRates.buildProfile.
- C4 authority: C4/Lisvus rate configuration defaults > pre-cutover L2Solo JS reference
- Semantic owner: l2-cold-world-core (rewards) and l2-server progression/config; row owner: m2-d1
- Public citations: `l2solo-js-progression-rates`, `l2solo-rust-cold-world-core-rewards`, `lisvus-rates-properties`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/rates-profile.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/rewards.rs::progression_preset_multiplier`, `crates/l2-cold-world-core/src/rewards.rs::quest_rates`, `crates/l2-cold-world-core/src/rewards.rs::quest_adena_rate`; runtime: `crates/l2-server/src/config.rs::build_server_config`, `crates/l2-server/src/game_server/kill_rewards.rs::reward_rate_profile`, `crates/l2-server/src/game_server/progression.rs::grant_kill_experience`, `crates/l2-server/src/game_server/party_rewards.rs::grant_party_kill_experience`, `crates/l2-server/src/game_server/quests.rs::apply_step_and_notify`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/ProgressionRates.js`; symbols `PRESETS`, `buildProfile`, `numberOr`, `normalizePreset`, `questAdena`
- Data audit: Lisvus Rates.properties defaults (RateXp/RateSp/RateDropAdena/RateDropItems/RateDropSpoil/RateQuestReward*/RateKarmaExpLost all 1) compared with the profile vectors.
- Gap status: `partial` - Valid preset profiles match pre-cutover JS including spRate/spoilRate/questAdenaRate fallbacks and independent epicDrop; native config parses rate fallbacks at load time and stores RateProfile without quest fields (quest rates computed separately). G-07 non-standard xN preset parser extension is documented under rates.preset_normalization. L2NODE_PROGRESSION_RATE env override is JS QA only and stripped by the launcher; native uses [General] progressionPreset only.
- Issue: none

##### `rates.preset_normalization` - Progression preset normalization (G-07 xN extension)

- Rule mapping: registry rule `rates.preset_normalization`
- Area: Event, rate and preset scaling
- In scope: yes
- Formula: JS: preset = hasOwn(PRESETS, trim(lower(v))) ? v : 'x1'; native: v = trim(lower(v)); if v = 'x' + n and finite(n) > 0 then n else 1
- Model: No Lean model: string normalization table (x1/x10/x50) vs native positive xN parser; oracle vectors pin both JS reference and currentL2SoloBehavior.
- C4 authority: pre-cutover L2Solo JS reference for normalization; native QA extension documented in gap report G-07
- Semantic owner: l2-cold-world-core (rewards); row owner: m2-d1
- Public citations: `l2solo-js-progression-rates`, `l2solo-rust-cold-world-core-rewards`, `lisvus-rates-properties`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/rates-profile.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/rewards.rs::progression_preset_multiplier`; runtime: `crates/l2-server/src/game_server/kill_rewards.rs::reward_rate_profile`, `crates/l2-server/src/game_server/progression.rs::grant_kill_experience`, `crates/l2-server/src/game_server/party_rewards.rs::grant_party_kill_experience`, `crates/l2-server/src/game_server/quests.rs::effective_quest_adena_rate`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/ProgressionRates.js`; symbols `normalizePreset`, `PRESETS`
- Data audit: No data table; PRESETS = x1/x10/x50 audited in ProgressionRates.js.
- Gap status: `partial` - Standard presets x1/x10/x50 match pre-cutover JS. Non-standard xN remains an intentional native QA extension (G-07); documented in knownDivergences and vectors but not changed in this slice.
- Issue: none

##### `quest.adena_scaling` - Quest Adena (item 57) scaling by preset and quest Adena rate

- Rule mapping: registry rule `quest.adena_scaling`
- Area: Quest rewards and progression state
- In scope: yes
- Formula: questAdenaRate = preset * numberOr(questAdenaRate ?? questRewardRate, 1); grantedAdena = max(0, floor(authoredAdena * questAdenaRate))
- Model: C4Spec.Quest questAdenaEffectiveRate/questAdenaReward/floorClamped exact rational model; runtime f64 rate product and floor tested-only.
- C4 authority: pre-cutover L2Solo JS reference (ProgressionRates.questAdena, DeclarativeQuest, QuestService.rewardAdena) > Lisvus Rates.properties RateQuestRewardAdena > C4 quest reward data
- Semantic owner: l2-cold-world-core (rewards) + l2-server quest runtime + l2-quest-core (declarative floor); row owner: m2-d1
- Public citations: `l2solo-js-declarative-quest`, `l2solo-js-progression-rates`, `l2solo-js-quest-native`, `l2solo-js-quest-service`, `l2solo-js-quest-step`, `l2solo-rust-quest-beginner`, `l2solo-rust-quest-declarative`, `l2solo-rust-quest-low-level`, `lisvus-rates-properties`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Quest.lean`; status `proven`; theorems `C4Spec.Proofs.Quest.floorClamped_spec_of_nonneg`, `C4Spec.Proofs.Quest.floorClamped_natCast`, `C4Spec.Proofs.Quest.questAdenaReward_zero_adena`, `C4Spec.Proofs.Quest.questAdenaReward_zero_rate`, `C4Spec.Proofs.Quest.questAdenaReward_one_rate`, `C4Spec.Proofs.Quest.questAdenaReward_of_integer_rate`, `C4Spec.Proofs.Quest.questAdenaReward_bounds_of_nonneg_rate`, `C4Spec.Proofs.Quest.questAdenaReward_mono_adena`, `C4Spec.Proofs.Quest.questAdenaReward_mono_rate`, `C4Spec.Proofs.Quest.questAdenaEffectiveRate_override`, `C4Spec.Proofs.Quest.questAdenaEffectiveRate_fallback`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/quest-adena-scaling.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/rewards.rs::quest_adena_rate`, `crates/l2-quest-core/src/declarative.rs::compute_rewards`, `crates/l2-server/src/config.rs::GeneralConfig::resolved_quest_adena_rate`; runtime: `crates/l2-server/src/config.rs::build_server_config`, `crates/l2-server/src/game_server/quests.rs::effective_quest_adena_rate`, `crates/l2-server/src/game_server/quests.rs::build_actor_context`, `crates/l2-server/src/game_server/quests.rs::apply_step_and_notify`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/ProgressionRates.js`, `src/GameServer/Quest/DeclarativeQuest.js`, `src/GameServer/Quest/QuestService.js`, `src/QuestNative.js`; symbols `buildProfile`, `buildActorCtx`, `rewardAdena`, `normalizeQuestAdenaRate`, `questAdena`
- Data audit: Authored Q303 Adena 1000 and Q257 10-item bonus Adena 1000 / sale+bonus 1100 audited against pinned Rust quest definitions at the pre-cutover commit; vectors enumerate preset x1/x10/x50 and rate overrides.
- Gap status: `closed` - C4-D1-1 fixed in this branch: General.questAdenaRate (fallback questRewardRate) parsed, effective preset x rate passed into ActorContext, declarative floor unchanged. Q303 1000*10*3=30000, Q257 1100*10*3=33000, x1/rate1=1000, override 2.0=20000 tests green; G-09 updated. f64 rate/floor remains tested-only. Blank questAdenaRate INI semantics and the raw stage.gives item-57 exception (Q370 3600) are documented in knownDivergences and vectors.
- Issue: none
- Cross domains: D7

##### `karma.exp_wash` - EXP-driven karma wash and death-loss karma reduction

- Rule mapping: registry rule `karma.exp_wash`
- Area: Death, karma and PK loss
- In scope: yes
- Formula: wash = max(0, floor(|exp| / 260)); lost = min(max(0, karmaHeld), wash); applied = (path = death_exp_loss and pvpZone) ? 0 : lost; karmaAfter = max(0, karmaHeld - applied)
- Model: C4Spec.Karma karmaWashForExperience/karmaLostForExperience integer model plus caller PvP-zone suppression; discovered in D1 as C2.
- C4 authority: C4/Lisvus karma wash (PcStat.addExp; PVP.properties MinKarma/MaxKarma/XPDivider/BaseKarmaLost) > pre-cutover L2Solo JS (Karma.js, DeathExperience.karmaLost, ExperienceReward)
- Semantic owner: l2-cold-world-core (karma) + l2-server progression/death runtime; row owner: m2-d1
- Public citations: `l2solo-js-death-experience`, `l2solo-js-die`, `l2solo-js-experience-reward`, `l2solo-js-karma`, `lisvus-pc-death`, `lisvus-pcstat`, `lisvus-pvp-properties`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Karma.lean`; status `proven`; theorems `C4Spec.Proofs.Karma.karmaWashForExperience_spec`, `C4Spec.Proofs.Karma.karmaWashForExperience_mono`, `C4Spec.Proofs.Karma.karmaWashForExperience_zero`, `C4Spec.Proofs.Karma.karmaWashForExperience_known_values`, `C4Spec.Proofs.Karma.karmaLostForExperience_le_held`, `C4Spec.Proofs.Karma.karmaLostForExperience_le_wash`, `C4Spec.Proofs.Karma.karmaLostForExperience_zero_held`, `C4Spec.Proofs.Karma.karmaLostForExperience_eq_held_of_wash_ge`, `C4Spec.Proofs.Karma.karmaLostForExperience_eq_wash_of_wash_le`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/karma-exp-wash.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/karma.rs::karma_wash_for_experience`, `crates/l2-cold-world-core/src/karma.rs::karma_lost_for_experience`, `crates/l2-cold-world-core/src/karma.rs::death_karma_wash`, `crates/l2-cold-world-core/src/karma.rs::KARMA_XP_DIVIDER`, `crates/l2-c4-rules-core/src/pvp.rs::PK_KILL_MIN_KARMA`, `crates/l2-c4-rules-core/src/pvp.rs::PK_KILL_MAX_KARMA`; runtime: `crates/l2-server/src/game_server/progression.rs::apply_karma_wash_after_exp_gain`, `crates/l2-server/src/game_server/death.rs::on_player_died`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Actor/Generics/Die.js`, `src/GameServer/Actor/Generics/ExperienceReward.js`, `src/GameServer/Karma.js`, `src/GameServer/Progression/DeathExperience.js`; symbols `die`, `experienceReward`, `karmaLost`, `karmaLostForExperience`, `karmaWashForExperience`
- Data audit: Lisvus PVP.properties defaults audited: MinKarma 240, MaxKarma 10000, XPDivider 260, BaseKarmaLost 0; vector values match Karma.js.
- Gap status: `partial` - Pure integer wash/lost and the death PvP-zone suppression helper are proven/vector-pinned; EXP-gain wash and non-PvP death wash are wired in progression.rs/death.rs. The death call site passes ctx.pvp_zone through death_karma_wash, but native has no PvP-zone model so it stays false at runtime (G-03 partial/#295). PvP-zone suppression is a reference-formula transcription from the unexported DeathExperience.karmaLost path; the generator's Karma.js replay covers karmaWashForExperience/karmaLostForExperience only. i32/i64 edge behaviour is tested-only.
- Issue: [#295](https://github.com/TON14/L2Solo/issues/295)
- Cross domains: D5

##### `pvp.kill_tally` - PvP/PK kill outcome matrix, tally transitions and kill karma

- Rule mapping: registry rule `pvp.kill_tally`
- Area: Death, karma and PK loss
- In scope: yes
- Formula: outcome = killOutcome(killerKarma, victimKarma, victimFlagged, mutualWar, victimIsPlayer); award = (outcome in {pk,karma}) ? min(10000, 240*max(1,floor(pk/2))*max(1,floor(max(1, killerLevel) / max(1, victimLevel)))) : 0; tally = {pvp + (outcome=pvp), pk + (outcome=pk), karma + award}
- Model: C4Spec.Pvp KillOutcome/flagsAttacker/killOutcome/PvpTally/tallyAfterKill plus C4Spec.Karma.pkKillKarma integer model; discovered in D1 as C5.
- C4 authority: C4/Lisvus PvP/PK rules (PVP.properties defaults, L2PcInstance.onKillUpdatePvPKarma/increasePkKillsAndKarma) > pre-cutover L2Solo JS (PvpRules.js, Karma.js, ReceivedHit.creditKill)
- Semantic owner: l2-c4-rules-core (pvp) + l2-cold-world-core (karma) + l2-server pvp runtime; row owner: m2-d1
- Public citations: `l2solo-js-karma`, `l2solo-js-pvp-rules`, `l2solo-js-received-hit`, `lisvus-pc-death`, `lisvus-pvp-properties`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Pvp.lean`; status `proven`; theorems `C4Spec.Proofs.Pvp.flagsAttacker_true_iff`, `C4Spec.Proofs.Pvp.killOutcome_flagged_white_pair`, `C4Spec.Proofs.Pvp.killOutcome_mutual_war`, `C4Spec.Proofs.Pvp.killOutcome_karma_victim`, `C4Spec.Proofs.Pvp.killOutcome_flagged_victim_by_karma_killer`, `C4Spec.Proofs.Pvp.killOutcome_white_unflagged_player`, `C4Spec.Proofs.Pvp.killOutcome_karma_killer_unflagged_player`, `C4Spec.Proofs.Pvp.killOutcome_summon_white_unflagged`, `C4Spec.Proofs.Pvp.killOutcome_summon_pvp_branches_none`, `C4Spec.Proofs.Pvp.killOutcome_not_player`, `C4Spec.Proofs.Pvp.tallyAfterKill_pk`, `C4Spec.Proofs.Pvp.tallyAfterKill_karma`, `C4Spec.Proofs.Pvp.tallyAfterKill_pvp`, `C4Spec.Proofs.Pvp.tallyAfterKill_none`, `C4Spec.Proofs.Pvp.tallyAfterKill_karma_reads_before_pk`, `C4Spec.Proofs.Pvp.tallyAfterKill_karma_le_max`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/pvp-kill-tally.json`
- Rust implementation: pureCore: `crates/l2-c4-rules-core/src/pvp.rs::flags_attacker`, `crates/l2-c4-rules-core/src/pvp.rs::pk_kill_karma`, `crates/l2-c4-rules-core/src/pvp.rs::kill_outcome`, `crates/l2-c4-rules-core/src/pvp.rs::tally_after_kill`, `crates/l2-c4-rules-core/src/pvp.rs::PVP_FLAG_MS`, `crates/l2-cold-world-core/src/karma.rs::pk_kill_karma`; runtime: `crates/l2-server/src/game_server/pvp.rs::on_bot_killed`, `crates/l2-server/src/game_server/pvp.rs::bot_attack_flags_attacker`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/PvpRules.js`, `src/GameServer/Karma.js`, `src/GameServer/Actor/Generics/ReceivedHit.js`; symbols `FLAG_MS`, `KILL_OUTCOMES`, `flagsAttacker`, `killOutcome`, `tallyAfterKill`, `pkKillKarma`, `creditKill`
- Data audit: Lisvus PVP.properties audited: MinKarma 240, MaxKarma 10000, XPDivider 260, AwardPKKillPVPPoint True, PvPVsNormalTime 40000, PvPVsPvPTime 20000; JS PvpRules constants match MinKarma/MaxKarma and FLAG_MS 15000.
- Gap status: `partial` - Pure outcome matrix, tally transitions and karma formula proven and vectors cross-checked against PvpRules.js/Karma.js. Runtime wires only player-vs-bot kills; player-vs-player/summon credit and arena/siege/PvP-zone suppression at the caller remain open (issues 332 and 295).
- Issue: [#332](https://github.com/TON14/L2Solo/issues/332)
- Cross domains: D5

##### `servitor.exp_penalty` - Servitor EXP penalty by summon skill id

- Rule mapping: registry rule `servitor.exp_penalty`
- Area: Pet and servitor reward shares
- In scope: yes
- Formula: pct = table(skillId): 1331..1333=5; 1276..1278=10; {25,283,1129,1334}=15; {301,1111,1128,1226}=30; {1154,1225,1227,1228}=90; else 0. Owner EXP = baseShareExp * (1 - pct/100) before rate/expMul rounding; SP unaffected in JS.
- Model: C4Lean.Proofs.servitor_exp_penalty_spec over the Aeneas-extracted pure table; owner EXP multiplier/SP semantics documented as unwired runtime pipeline.
- C4 authority: C4/Lisvus skill expPenalty data (pinned skill XML ranges; L2SkillSummon/L2SummonInstance) > pre-cutover L2Solo JS C4RulesNative
- Semantic owner: l2-c4-rules-verified (servitor penalty table) + l2-c4-rules-core re-export; row owner: m2-d1
- Public citations: `l2solo-js-c4-rules-native`, `l2solo-js-npc-died`, `l2solo-rust-c4-rules-verified`, `lisvus-attackable`, `lisvus-party`, `lisvus-skill-summon`, `lisvus-skills-xml-0000-0099`, `lisvus-skills-xml-0200-0299`, `lisvus-skills-xml-0300-0399`, `lisvus-skills-xml-1100-1199`, `lisvus-skills-xml-1200-1299`, `lisvus-skills-xml-1300-1399`, `lisvus-summon-instance`
- Lean: module `crates/l2-c4-rules-lean/C4Lean/Proofs.lean`; status `proven`; theorems `C4Lean.Proofs.servitor_exp_penalty_spec`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/servitor-exp-penalty.json`
- Rust implementation: pureCore: `crates/l2-c4-rules-verified/src/lib.rs::servitor_exp_penalty_pct`, `crates/l2-c4-rules-core/src/lib.rs::servitor_exp_penalty_pct`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/C4RulesNative.js`, `src/GameServer/Actor/Generics/NpcDied.js`; symbols `servitorExpPenaltyPct`, `npcDied`
- Data audit: All 18 nonzero expPenalty skill ids verified against Lisvus fdc7e33 XML ranges 0000-0099, 0200-0299, 0300-0399, 1100-1199, 1200-1299, 1300-1399; L2Solo table matches exactly; unknown/boundary ids return 0.
- Gap status: `open` - Pure table proven and vectors pin all mapped/nonzero/boundary skill ids; runtime hook absent (G-05, tracked in https://github.com/TON14/L2Solo/issues/322) and SummonState lacks the summon skill id. Owner EXP penalty application/rounding is documented but not wired. Pet/servitor rule family F1-F5/F7 is now registered separately (pet.owner_share, pet.damage_share, pet.level_penalty, pet.xp_rates_and_caps, pet.death_loss, pet.reward_pipeline) as tested-only models with issue 322.
- Issue: [#322](https://github.com/TON14/L2Solo/issues/322)
- Cross domains: D3

##### `D1.sp-sources-caps` - SP sources residual: runtime wiring of giveSp, clan quest SP, pet SP and event SP

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: EXP/SP award sources and kill rewards
- In scope: yes
- Formula: Kill/party/quest SP scaling is covered by exp.kill_pipeline_rounding, exp.party_* and quest.reward_scaling; the standalone SP sources are registered as rules: sp.give_sp_skill (Scroll of SP 2167, issue 341), quest.clan_sp_reward (Q501/Q503, issue 292), pet.xp_rates_and_caps (pet SP cap 2,147,483,647, issue 322) and event.seven_signs_festival_kill (no event SP, issue 333).
- Model: C4Spec/Sp.lean, C4Spec/QuestState.lean and C4Spec/Pet.lean model the SP sources/caps; vectors pin the data and formulas. Residual is runtime wiring (giveSp, clan quests, pet domain, festival), not missing coverage.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-cold-world-core (rewards) and l2-server progression/quest paths; row owner: cov-d1d8
- Public citations: `l2solo-js-c4-skill-effects`, `l2solo-js-active-skills-data`, `l2solo-js-clan-alliance-service`, `l2solo-js-clan-ambition-service`, `l2solo-js-pet-rules`, `l2solo-js-festival`, `l2solo-js-progression-rates`, `l2solo-js-quest-step`, `l2solo-js-experience-reward`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No standalone SP-source/cap vectors yet; kill/quest SP remains covered by existing exp/quest vectors.
- Rust implementation: Discovery target: l2-cold-world-core rewards and l2-server progression/party/quest SP paths.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Progression/MobExperience.js, src/GameServer/Actor/Generics/ExperienceReward.js, src/GameServer/Quest/QuestStep.js, src/GameServer/World/Generics/NpcRewards.js
- Data audit: Planned: audit SP caps and reward tables against public C4/Lisvus/Mobius data.
- Gap status: `partial` - SP sources and caps now have registered rules (sp.give_sp_skill, quest.clan_sp_reward, pet.xp_rates_and_caps, event.seven_signs_festival_kill) with vectors/models. Runtime wiring remains open: skill 2167 giveSp handler (issue 341; this row links the primary SP runtime gap), Q501/Q503 clan quest SP (issue 292), pet SP cap/pet domain (issue 322) and Seven Signs festival (issue 333).
- Issue: [#341](https://github.com/TON14/L2Solo/issues/341)
- Cross domains: D7
- Plan: Wire the registered SP-source rules in their owning slices: giveSp in hot skills (issue 341), Q501/Q503 in the clan quest port (issue 292), pet SP cap in the pet domain (issue 322), festival override in the Seven Signs runtime (issue 333); keep f64 SP rounding tested-only.

##### `D1.level-cap-award-clamping` - Level-cap residual: admin set-level clamp parity (non-C4 tooling)

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Level cap, max-level and award clamping
- In scope: yes
- Formula: Core cap/award/over-cap and level-up skill selection are registered (progression.max_level, progression.exp_cap_award, progression.level_resolution, progression.overcap_policy, progression.level_up_skills). Remaining scope: admin set-level clamp parity under contentCap (pre-cutover AdminSetLevel clamps to General.maxLevel only; native clamps to the effective cap).
- Model: C4Spec/Progression, ProgressionLean, C4Refinement and C4Spec/LevelUp cover cap/award/level-resolution/skill selection; admin tooling clamp is not a C4 rule and is not Lean-modelled.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-progression-lean + l2-server progression; row owner: cov-d1d8
- Public citations: `l2solo-js-progression-cap`, `l2solo-js-experience-reward`, `lisvus-playablestat`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - Cap/award/level-resolution vectors live with the new proven rule rows in oracle-vectors/progression-cap.json.
- Rust implementation: Reference models exist in crates/l2-progression-lean and crates/l2-c4-refinement-lean; record the runtime call-site map for cap/max-level helpers.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Progression/ProgressionCap.js, src/GameServer/Actor/Generics/ExperienceReward.js, src/GameServer/Actor/Generics/LevelUp.js
- Data audit: Planned: audit max-level and cap configuration/data values and level-up rollover behavior.
- Gap status: `partial` - Cap/award/level-resolution/over-cap/level-up-skill rules are registered with proofs and vectors. Residual is the admin set-level tooling clamp under contentCap (non-C4 QA parity; native clamps to effective cap, JS AdminSetLevel uses General.maxLevel only); tracked with the progression parity follow-up in issue 287.
- Issue: [#287](https://github.com/TON14/L2Solo/issues/287)
- Cross domains: D8
- Plan: Track admin set-level contentCap clamp parity with the progression parity follow-up (issue 287) or align it if QA relies on contentCap; keep config validation and admin tests outside Lean claims.

##### `D1.karma-pk-death-loss` - Karma and PK death residual: item drops and death-context wiring

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Death, karma and PK loss
- In scope: yes
- Formula: Registered rules: death.penalty_context_derivation, death.karma_item_drop, death.npc_kill_item_drop (C4 non-karma NPC-killer branch, issue 342), karma.exp_wash and pvp.kill_tally (issue 332). Remaining: player-vs-player kill credit, PvP-zone/festival/GM guards, arena/duel runtime model and D2 non-droppable item taxonomy.
- Model: C4Spec/DeathPenalty, Karma and Pvp cover no-penalty predicates, wash/lost and outcome/tally; death-context derivation and PK-drop/NPC-drop plans are pure reference helpers pinned by oracle vectors. Arena/duel, PvP-zone, festival and GM models are absent.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server death/karma paths + l2-cold-world-core (death); row owner: cov-d1d8
- Public citations: `l2solo-js-clan-war-runtime`, `l2solo-js-death-experience`, `l2solo-js-die`, `l2solo-js-karma`, `l2solo-js-pk-death-drop`, `l2solo-js-pk-drop-policy`, `l2solo-js-pvp-rules`, `l2solo-js-siege-runtime`, `lisvus-pc-death`, `lisvus-pcstat`, `lisvus-pvp-properties`, `lisvus-rates-properties`, `mobius-player`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - death-context-derivation.json and pk-item-drop.json pin the derivation and PK-drop rules; pk-item-drop.json is cross-checked through real PkDropPolicy.js and a Die.js replay with a PkDeathDrop stub (PkDeathDrop.js is not loaded); karma-exp-wash.json and pvp-kill-tally.json pin the integer rules, with Karma.js replay covering wash/lost only.
- Rust implementation: l2-server death.rs (context derivation + PK drop); l2-cold-world-core death.rs, karma.rs and pk_drop.rs; l2-c4-rules-core pvp.rs; C4Spec/DeathPenalty, Karma and Pvp.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Actor/Generics/Die.js, PkDeathDrop.js, ReceivedHit.js, Bot/AI/BotPvpThreats.js, Siege/Runtime.js, Siege/CastleSiege.js, Clan/ClanWarRuntime.js, Clan/ClanWarRules.js, World/ArenaDuelService.js, PkDropPolicy.js, Progression/DeathExperience.js
- Data audit: Lisvus Rates/PVP defaults for the PK drop audited (KarmaDropLimit=10, KarmaRateDrop=70, KarmaRateDropItem/Equip/EquipWeapon 50/40/10, MinimumPKRequiredToDrop=5); derivation mapping audited against Die.js/ReceivedHit and the siege/clan-war/arena helpers.
- Gap status: `partial` - death.penalty_context_derivation, death.karma_item_drop, death.npc_kill_item_drop, karma.exp_wash and pvp.kill_tally are registered with vectors; the C4 non-karma NPC-killer drop branch is reference-only (issue 342). Open: arena/duel, PvP-zone, event, festival and killer-siege-NPC contexts; explicit no-penalty runtime caller; player-vs-player kill credit (issues 332/295); D2 non-droppable taxonomy.
- Issue: [#295](https://github.com/TON14/L2Solo/issues/295)
- Cross domains: D5
- Plan: Wire remaining death contexts when their models exist; implement player-vs-player kill credit and PvP-zone/festival guards (#332/#295); decide the NPC-killer drop branch (#342) with D2 item taxonomy; keep G-03/G-04/G-12 flags in sync.

##### `D1.mass-pet-resurrection` - Mass and pet resurrection runtime wiring (pure rules/vectors covered)

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Resurrection (single, mass, pet)
- In scope: yes
- Formula: 1254: caster-centered corpse_ally target selection (dead clan/alliance within radius 900, self excluded) with per-target WIT-scaled 1254 recovery and pending-death restoration; 2179: raw power 100 restores round(lostExp * clamp(recovery,0,100)/100) and recomputes pet level from data/Pets/c4-stats.json. Hot runtime still rejects both 1254 and 2179 explicitly.
- Model: Pure rules and vectors exist in resurrect.mass, resurrect.pet, resurrect.skill_recovery, resurrect.death_restoration and resurrect.entitlement_lifecycle (C4Spec/Resurrect.lean proofs for scope/selection/restore/pet/lifecycle). The hot multi-target cast flow and hot pet/summon domain remain unmodelled and unwired.
- C4 authority: C4 public skill data/Lisvus skill XML 1254 and 2179 > pre-cutover L2Solo JS Attack/PetRuntime/PetRules/SummonControl/DeathExperience at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server skills resurrection paths + missing hot pet/summon domain; row owner: cov-d1d8
- Public citations: `l2solo-js-attack`, `l2solo-js-skill-exec`, `l2solo-js-c4-skill-effects`, `l2solo-js-pet-runtime`, `l2solo-js-pet-rules`, `l2solo-js-summon-control`, `l2solo-js-backpack`, `lisvus-skills-xml-1200-1299`, `lisvus-skills-xml-2100-2199`, `lisvus-pet-instance`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/resurrect-mass-pet.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/resurrect.rs::mass_resurrect_targets`, `crates/l2-cold-world-core/src/resurrect.rs::pet_revive_restored_exp`; runtime: `crates/l2-server/src/game_server/skills.rs::is_supported_resurrect_skill`, `crates/l2-server/src/game_server/skills.rs::handle_skill_use_request`, `crates/l2-server/src/game_server/skills.rs::apply_resurrection_skill`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Actor/Attack.js`, `src/GameServer/Actor/Generics/SkillExec.js`, `src/GameServer/Pets/PetRuntime.js`, `src/GameServer/Pets/PetRules.js`, `src/GameServer/Npc/SummonControl.js`; symbols `resolveSkillTargets`, `startCast`, `revive`, `levelFor`, `revivePet`
- Data audit: 1254 base powers 0/20/30/40/50/55 and radius 900 audited from Lisvus 1200-1299.xml/pre-cutover active.json; 2179 power 100/item 6387 and pet EXP table audited from Lisvus 2100-2199.xml, pre-cutover active.json and data/Pets/c4-stats.json.
- Gap status: `open` - M2-3 moved mass target selection, per-target restore, pet revive formula and entitlement/restoration formulas from unmodelled to pure rules + vectors; runtime 1254/2179 remain explicitly rejected (ActionFailed 0x25) because no multi-target cast pipeline or hot pet domain exists (G-08, issue 295). Pet reward/death rules are registered separately under issue 322.
- Issue: [#295](https://github.com/TON14/L2Solo/issues/295)
- Cross domains: D3
- Plan: Keep explicit rejection of 1254/2179 until a multi-target cast flow and hot pet/summon domain exist; when added, wire selection/restore from l2-cold-world-core::resurrect with the existing rejection tests updated, and add real-request tests for mass targets and pet revive.

##### `D1.pet-servitor-shares` - Pet and servitor reward residual: runtime hook and hot pet domain

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Pet and servitor reward shares
- In scope: yes
- Formula: servitor.exp_penalty and the pet rule family (pet.owner_share, pet.damage_share, pet.level_penalty, pet.xp_rates_and_caps, pet.death_loss, pet.reward_pipeline) are registered as tested-only rules with models and vectors (issues 322/295); remaining is the hot pet/servitor runtime domain, SummonState summon skill id and owner EXP penalty call site.
- Model: C4Lean.Proofs.servitor_exp_penalty_spec proves the pure table; C4Spec/Pet.lean models owner/damage shares, level penalty, caps, death loss and revive; the hot pet/servitor reward pipeline and SummonState skill-id wiring remain unmodelled/absent.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-cold-world-core (rewards) + l2-server pet/summon paths (not yet present); row owner: cov-d1d8
- Public citations: `l2solo-js-npc-died`, `l2solo-js-c4-rules-native`, `l2solo-js-pet-rules`, `l2solo-js-pet-runtime`, `l2solo-js-pet-stats-data`, `lisvus-skill-summon`, `lisvus-summon-instance`, `lisvus-pet-instance`, `lisvus-pcstat`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - The servitor penalty table vectors live in oracle-vectors/servitor-exp-penalty.json; pet-share vectors are not yet emitted.
- Rust implementation: crates/l2-c4-rules-verified::servitor_exp_penalty_pct exists but has no runtime call site; native l2-server has no pet attack/item domain yet (G-05).
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Actor/Generics/NpcDied.js, src/GameServer/Actor/Generics/ExperienceReward.js, src/GameServer/Npc/SummonControl.js
- Data audit: Planned: audit pet/servitor penalty percentages and share rules against public C4 data.
- Gap status: `open` - servitor.exp_penalty and pet rules F1-F5/F7 are registered with models/vectors; the native server still has no hot pet/summon reward domain, SummonState lacks the summon skill id and servitor_exp_penalty_pct has no runtime call site (G-05, issue 322).
- Issue: [#322](https://github.com/TON14/L2Solo/issues/322)
- Cross domains: D3
- Plan: Build the hot pet/servitor reward stages from the tested-only rules: expose the summon skill id, record/reward pet damage, split owner share, apply the servitor EXP penalty, award pet exp/sp/level and death/revive; add runtime tests for the vector cases and close issue 322.

##### `D1.event-rates-presets` - Event rate residual: Seven Signs festival runtime and event multipliers

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Event, rate and preset scaling
- In scope: yes
- Formula: rates.progression_profile and rates.preset_normalization are registered (tested-only with vectors); event.seven_signs_festival_kill is registered with festivalRun override/offering vectors. Remaining: Seven Signs festival runtime rooms/waves (#333), festival death quartering context (#295) and Christmas event drops (D2).
- Model: Profile/preset composition is vector-pinned; event.seven_signs_festival_kill has a reference transcription with vectors; festival runtime and event multipliers are not yet modelled.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-cold-world-core (rewards) + l2-server progression rates; row owner: cov-d1d8
- Public citations: `l2solo-js-progression-rates`, `lisvus-rates-properties`, `l2solo-js-npc-rewards`, `l2solo-js-festival`, `l2solo-js-seven-signs`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - Profile/preset vectors live in oracle-vectors/rates-profile.json; event override vectors are not yet emitted.
- Rust implementation: Discovery target: progression_preset_multiplier and kill/quest/drop rate consumers.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/ProgressionRates.js, src/GameServer/Events/Christmas.js, src/GameServer/Actor/Generics/NpcDied.js, src/GameServer/Quest/QuestStep.js
- Data audit: Planned: audit preset and event rate configuration values and compose order against public references.
- Gap status: `partial` - Profile/preset and festival kill-override rules are registered and vector-pinned; G-07 xN extension and JS-only L2NODE_PROGRESSION_RATE are documented. Open: Seven Signs festival run/room runtime (#333), festival death quartering context (#295) and Christmas event drops (D2).
- Issue: [#333](https://github.com/TON14/L2Solo/issues/333)
- Plan: When the Seven Signs festival runtime lands (#333), wire festivalRun tags and Festival.kill with the registered vectors and the festival death context; keep Christmas drops with D2 item/event data.

##### `progression.level_up_skills` - Level-up class skill award selection and non-downgrading upsert

- Rule mapping: registry rule `progression.level_up_skills`
- Area: Level cap, max-level and award clamping
- In scope: yes
- Formula: for each tree entry e: requested = max{row.level : row.pLevel <= targetLevel}; resolved = max{defLevel : defLevel <= requested}; upsert when resolved > stored; storedAfter = max(stored, resolved)
- Model: C4Spec/LevelUp.lean selectSkillLevel/resolveSkillLevel/awardedSkillLevel model (highest eligible pLevel, highest defined level <= request, non-downgrade, idempotence, final-level jump); tree/definition data and vectors; integer selection is proven and runtime packet ordering is covered by runtime tests.
- C4 authority: C4 class skill trees and public C4 skill data (data/Skills/Tree/tree.json, active/passive/switch definitions) > pre-cutover L2Solo JS Skillset/LevelUp at commit b7df731ac > Lisvus PcStat.addLevel/rewardSkills
- Semantic owner: l2-server level-up/progression paths + data/Skills loaders (l2-world-data/data_loader); row owner: cov-d1d8
- Public citations: `l2solo-js-level-up`, `l2solo-js-skillset`, `l2solo-data-skills-tree`, `l2solo-js-active-skills-data`, `lisvus-playablestat`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/LevelUp.lean`; status `proven`; theorems `C4Spec.Proofs.LevelUp.selectSkillLevel_mem`, `C4Spec.Proofs.LevelUp.selectSkillLevel_bound`, `C4Spec.Proofs.LevelUp.selectSkillLevel_some_iff`, `C4Spec.Proofs.LevelUp.resolveSkillLevel_mem`, `C4Spec.Proofs.LevelUp.resolveSkillLevel_bound`, `C4Spec.Proofs.LevelUp.resolveSkillLevel_some_iff`, `C4Spec.Proofs.LevelUp.awardedSkillLevel_ge_stored`, `C4Spec.Proofs.LevelUp.awardedSkillLevel_ge_resolved`, `C4Spec.Proofs.LevelUp.awardedSkillLevel_no_downgrade`, `C4Spec.Proofs.LevelUp.awardedSkillLevel_idempotent`, `C4Spec.Proofs.LevelUp.levelUpTarget_eq`, `C4Spec.Proofs.LevelUp.awardApplies_iff`, `C4Spec.Proofs.LevelUp.awardApplies_false_of_le`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/progression-level-up.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/progression.rs::award_skills_for_class_and_level`, `crates/l2-server/src/game_server/progression.rs::apply_level_up_sequence`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Actor/Generics/LevelUp.js`, `src/GameServer/Actor/Skillset.js`, `data/Skills/Tree/tree.json`, `data/Skills/Active/active.json`; symbols `levelUp`, `awardSkills`, `createOrUpdateSkill`, `pLevel`, `level`
- Data audit: Data audit in oracle-vectors/progression-level-up.json: 89 class trees, 510 distinct skill ids, 1,638 tree entries, 0 tree ids missing from active+passive+switch skill definitions; representative classes 0/10/44/118 and levels 1/5/10/20/40/78 pinned; tree data/Skills/Tree/tree.json hash in citations. Skills 194/239 are ordinary pLevel-1 tree rows (no removal/grant step in pre-cutover JS).
- Gap status: `closed` - Tree-driven selection, resolution and non-downgrade match Skillset.awardSkills; native implements the sequence on kill/party/quest/admin level-up paths with runtime tests. Pre-cutover LevelUp.js/Skillset.js contain no Lucky-194 removal or Expertise-grant step (194/239 are ordinary pLevel-1 tree entries); C4/Lisvus-specific bonus-skill handling is outside this tree rule. No open discrepancy.
- Issue: none
- Cross domains: D3, D7

##### `exp.kill_reward_eligibility` - Kill reward participant eligibility, reward level and attackable/dead guards

- Rule mapping: registry rule `exp.kill_reward_eligibility`
- Area: EXP/SP award sources and kill rewards
- In scope: yes
- Formula: eligible = attackable && killerAlive && killerInWorld && killerDistance <= 2500; eligibleParty = [p : p.alive && p.inWorld && p.distance <= 2500]; rewardLevel = max(killerLevel, max(eligibleParty levels)); dead killer or non-attackable -> no reward
- Model: C4Spec/Eligibility.lean killRewardEligible/withinKillRange/rewardLevel predicates; vectors cross-check the gap factor through real MobExperience.rewards; the owner-resolved killer-level case treats the input as the resolved owner (resolution itself is runtime-tested) and runtime distance checks remain tested-only.
- C4 authority: C4/Lisvus kill reward eligibility and party range (L2Attackable/L2Party) > pre-cutover L2Solo JS NpcDied.rewardParticipants/MobExperience at commit b7df731ac
- Semantic owner: l2-party-core shares + l2-server party/solo kill reward paths; row owner: cov-d1d8
- Public citations: `l2solo-js-npc-died`, `l2solo-js-mob-experience`, `l2solo-js-party-math`, `l2solo-js-experience-reward`, `lisvus-attackable`, `lisvus-party`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Eligibility.lean`; status `proven`; theorems `C4Spec.Proofs.Eligibility.killRewardEligible_iff`, `C4Spec.Proofs.Eligibility.killRewardEligible_false_of_not_attackable`, `C4Spec.Proofs.Eligibility.killRewardEligible_false_of_dead`, `C4Spec.Proofs.Eligibility.killRewardEligible_false_of_out_of_range`, `C4Spec.Proofs.Eligibility.withinKillRange_at_radius`, `C4Spec.Proofs.Eligibility.withinKillRange_beyond_radius`, `C4Spec.Proofs.Eligibility.withinKillRange_pythagorean_boundary`, `C4Spec.Proofs.Eligibility.withinKillRange_pythagorean_beyond`, `C4Spec.Proofs.Eligibility.withinKillRange_negative_symmetric`, `C4Spec.Proofs.Eligibility.rewardLevel_nil`, `C4Spec.Proofs.Eligibility.rewardLevel_ge_killer`, `C4Spec.Proofs.Eligibility.rewardLevel_ge_member`, `C4Spec.Proofs.Eligibility.rewardLevel_known_values`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/exp-kill-eligibility.json`
- Rust implementation: pureCore: `crates/l2-party-core/src/shares.rs::PARTY_REWARD_RADIUS`, `crates/l2-party-core/src/shares.rs::PARTY_QUEST_MAX_HEIGHT_DIFFERENCE`; runtime: `crates/l2-server/src/game_server/party_rewards.rs::reward_participants`, `crates/l2-server/src/game_server/progression.rs::grant_kill_experience`, `crates/l2-server/src/game_server/kill_rewards.rs::resolve_player_killer`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Actor/Generics/NpcDied.js`, `src/GameServer/Progression/MobExperience.js`, `src/GameServer/Actor/PartyRewardMath.js`, `src/GameServer/Actor/Generics/ExperienceReward.js`; symbols `npcDied`, `rewardParticipants`, `levelOf`, `rewards`
- Data audit: Vectors pin the 2500 radius boundary (2500 admitted, 2501 excluded), dead/out-of-world/out-of-range party exclusions, non-attackable NPC, dead killer, rewardLevel = max(participant levels, killer level) and an owner-resolved killer-level case (runtime summon-owner resolution is tested in runtime tests, not vector-pinned); gap EXP/SP cross-checked against real MobExperience.rewards with base rewards 1000-3000.
- Gap status: `partial` - Native party/solo eligibility matches the pre-cutover 2500 radius and dead-killer early return; summon hits resolve to the owner in kill_rewards::resolve_player_killer and party_rewards::resolve_killer. Residual differences: pre-cutover JS/native use fixed 2500 while Lisvus ALT_PARTY_RANGE is configurable (reference divergence); native lacks bot-companion party semantics (issue 291); full-template reward vs Lisvus damage-over-total-HP distribution is an architecture divergence (gap-report item 8).
- Issue: [#291](https://github.com/TON14/L2Solo/issues/291)
- Cross domains: D5, D3

##### `exp.exp_mul_application` - EXP-only expMul application (Expertise grade penalty and EXP buffs)

- Rule mapping: registry rule `exp.exp_mul_application`
- Area: EXP/SP award sources and kill rewards
- In scope: yes
- Formula: killExp = max(0, round(shareExp * expRate * expMul)); killSp = max(0, round(shareSp * spRate)); questExp = max(0, round(stepExp * questExpRate * expMul)); questSp = max(0, round(stepSp * questSpRate))
- Model: C4Spec/ExpMul.lean killExp/killSp/questExp/questSp + pipeline pairs: SP independence of expMul, expMul=0/1 identities, expertise 0.22 and half-tie rounding; runtime f64 and Expertise stat sources tested-only.
- C4 authority: L2Solo pre-cutover JS reward ordering (ExperienceReward/QuestStep/EffectStats) > C4/Lisvus reference divergence (Lisvus applies EXPSP_RATE to EXP and SP)
- Semantic owner: l2-cold-world-core rewards + l2-server progression/party/quest reward paths + stat_sources exp_mul; row owner: cov-d1d8
- Public citations: `l2solo-js-experience-reward`, `l2solo-js-quest-step`, `l2solo-js-effect-stats`, `lisvus-attackable`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/ExpMul.lean`; status `proven`; theorems `C4Spec.Proofs.ExpMul.killSp_independent_of_expMul`, `C4Spec.Proofs.ExpMul.questSp_independent_of_expMul`, `C4Spec.Proofs.ExpMul.killExp_zero_share`, `C4Spec.Proofs.ExpMul.killSp_zero_share`, `C4Spec.Proofs.ExpMul.questExp_zero_step`, `C4Spec.Proofs.ExpMul.killExp_zero_mul`, `C4Spec.Proofs.ExpMul.killSp_zero_rate`, `C4Spec.Proofs.ExpMul.killExp_one_mul`, `C4Spec.Proofs.ExpMul.questExp_one_mul`, `C4Spec.Proofs.ExpMul.killExp_mono_mul`, `C4Spec.Proofs.ExpMul.killExp_expertise_penalty_100`, `C4Spec.Proofs.ExpMul.killExp_half_tie_rounds_up`, `C4Spec.Proofs.ExpMul.questExp_expertise_penalty_100`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/exp-mul-application.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/rewards.rs::scale_kill_reward`; runtime: `crates/l2-server/src/game_server/progression.rs::actor_exp_mul`, `crates/l2-server/src/game_server/progression.rs::grant_kill_experience`, `crates/l2-server/src/game_server/party_rewards.rs::grant_party_kill_experience`, `crates/l2-server/src/game_server/quests.rs::execute_quest_outcome`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Actor/Generics/ExperienceReward.js`, `src/GameServer/Quest/QuestStep.js`, `src/GameServer/Effects/EffectStats.js`; symbols `experienceReward`, `apply`, `multiplier`
- Data audit: Vectors pin EXP-vs-SP asymmetry for kill and quest paths, Expertise 0.22 scaling, expMul 0/1, half-tie rounding (5 * 0.1 -> 1; 11 * 0.5 * 0.5 -> 3), fractional values and rate ordering; stat_sources tests pin the 0.22 Expertise grade penalty data path.
- Gap status: `closed` - Native applies actor_exp_mul in solo kill, party and quest paths; SP never takes expMul. Expertise grade penalty (0.22 when equipped rank exceeds Expertise) is implemented in stat_sources/effects and covered by D3 tests. The EXP-only choice diverges from Lisvus both-stat EXPSP_RATE and is recorded as a reference divergence; no open implementation discrepancy.
- Issue: none
- Cross domains: D3, D5

##### `sp.give_sp_skill` - Scroll of SP (skill 2167) giveSp effect and SP cap behavior

- Rule mapping: registry rule `sp.give_sp_skill`
- Area: EXP/SP award sources and kill rewards
- In scope: yes
- Formula: amount = round(Number(power) || 0) (signed; data powers are positive); spAfter = sp + amount (i64, no rate, no expMul); petSp = min(petSp + amount, 2147483647)
- Model: C4Spec/Sp.lean giveSpAmount/giveSp model a signed integer SP delta: nat powers 500/5000/100000, zero power, half-up rounding, negative power -5 -> sp - 5, and clampPetSp; runtime i64 saturation and item/UserInfo plumbing are tested-only. Runtime handler is absent (gap 341).
- C4 authority: C4 Scroll of SP skill 2167 public active-skill data > pre-cutover L2Solo JS C4SkillEffects.applyGiveSp at commit b7df731ac; native skill_rules_data metadata marks the semantic
- Semantic owner: l2-skills-core rule data + l2-server hot skill effect dispatch (missing giveSp branch); row owner: cov-d1d8
- Public citations: `l2solo-js-c4-skill-effects`, `l2solo-js-active-skills-data`, `l2solo-js-skill-exec`, `l2solo-js-backpack`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Sp.lean`; status `proven`; theorems `C4Spec.Proofs.Sp.giveSpAmount_natCast`, `C4Spec.Proofs.Sp.giveSpAmount_zero`, `C4Spec.Proofs.Sp.giveSpAmount_500`, `C4Spec.Proofs.Sp.giveSpAmount_5000`, `C4Spec.Proofs.Sp.giveSpAmount_100000`, `C4Spec.Proofs.Sp.giveSp_ge_sp`, `C4Spec.Proofs.Sp.giveSp_known`, `C4Spec.Proofs.Sp.giveSp_zero_power`, `C4Spec.Proofs.Sp.giveSp_half_rounds_up`, `C4Spec.Proofs.Sp.giveSp_negative_subtracts`, `C4Spec.Proofs.Sp.clampPetSp_le`, `C4Spec.Proofs.Sp.clampPetSp_eq_of_le`, `C4Spec.Proofs.Sp.clampPetSp_cap`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/sp-give-sp.json`
- Rust implementation: pureCore: `crates/l2-skills-core/src/skill_rules_data.rs::RULES`; runtime: `crates/l2-server/src/game_server/skills.rs::handle_skill_use_request`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Skills/C4SkillEffects.js`, `src/GameServer/Actor/Generics/SkillExec.js`, `src/GameServer/Actor/Backpack.js`, `data/Skills/Active/active.json`; symbols `applyGiveSp`, `GIVE_SP`, `startCast`, `useSkillItem`
- Data audit: Active skill data audit: skill 2167 levels 1/2/3 power 500/5000/100000, target self, hitTime 200, staticHitTime true, ssBoost 0; native skill_rules_data row matches giveSp/sp/self. Vectors cover SP 0/12345/100000/2147483647, fractional 12.5 -> 13, missing/non-numeric -> 0 and negative -5 -> amount -5, spAfter 95.
- Gap status: `open` - No hot giveSp handler exists in crates/l2-server/src/game_server/skills.rs (grep for giveSp/give_sp finds only the skill_rules_data metadata), so item/skill 2167 use adds no SP and emits no UserInfo refresh. Pure signed-delta model and vectors are ready; runtime fix tracked in issue 341, with hot-skill follow-ups 293/331.
- Issue: [#341](https://github.com/TON14/L2Solo/issues/341)
- Cross domains: D3
- Plan: Implement giveSp dispatch for skill 2167 in the hot skill effect handler: self target, add round(power) SP with no rate/expMul, persist SP, send UserInfo refresh, preserve reuse/hit time and loaded-shot clearing; add a real-request test with a Scroll of SP item or direct 2167 cast.

##### `party.group_scope` - Party-only reward sharing scope (no command-channel or raid-group share)

- Rule mapping: registry rule `party.group_scope`
- Area: Party, raid and command-channel rewards
- In scope: yes
- Formula: rewardScope = attacker party roster only (max 9); commandChannelMembers contribute 0 to bonus, cutoff weights and shares; raidBoss uses the ordinary party pipeline
- Model: C4Spec/Party.lean party bonus/cutoff/shares plus scope vectors: command-channel-like extra members are ignored; 9-member cap and raid-boss pipeline produce standard party values. Runtime roster has no command-channel model.
- C4 authority: C4/Lisvus party-only reward scope (L2Attackable/L2Party) > pre-cutover L2Solo JS NpcDied/PartyRewardMath at commit b7df731ac
- Semantic owner: l2-party-core shares + l2-server party reward paths; row owner: cov-d1d8
- Public citations: `l2solo-js-npc-died`, `l2solo-js-party-math`, `lisvus-attackable`, `lisvus-party`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/party-scope.json`
- Rust implementation: pureCore: `crates/l2-party-core/src/shares.rs::party_bonus`, `crates/l2-party-core/src/shares.rs::valid_member_indexes`, `crates/l2-party-core/src/shares.rs::shares_for_levels`; runtime: `crates/l2-server/src/game_server/party_rewards.rs::reward_participants`, `crates/l2-server/src/game_server/party_rewards.rs::grant_party_kill_experience`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Actor/Generics/NpcDied.js`, `src/GameServer/Actor/PartyRewardMath.js`; symbols `npcDied`, `rewardParticipants`, `partyRewardShares`, `sharesForLevels`, `partyBonus`, `validMemberIndexes`
- Data audit: Vectors pin the 9-entry bonus table (1.71 at 9 members; synthetic 10-entry clamp at 1.71), party-only cutoff/shares with 4 extra channel-like levels ignored, a 9-member 9000/900 split, and a raid-boss kill using the ordinary party pipeline; bonus/cutoff/shares cross-checked against real PartyRewardMath.
- Gap status: `closed` - Negative/scope rule: no command-channel or raid-group reward feature exists in pre-cutover JS, Lisvus reward math or native; party roster share math is covered by exp.party_* and cross-checked. Bot-only party extensions (l2-bot-party-core) delegate cutoff to l2-party-core and are not a player C4 rule. No runtime change expected.
- Issue: none
- Cross domains: D5

##### `death.npc_kill_item_drop` - C4 non-karma NPC-killer death item-drop branch (PlayerRateDrop)

- Rule mapping: registry rule `death.npc_kill_item_drop`
- Area: Death, karma and PK loss
- In scope: yes
- Formula: guards pass -> roll u < PlayerRateDrop/100; if hit, for each eligible candidate: unequipped 70%, equipped weapon 5%, other equipped 25%, stop after PlayerDropLimit=3; ineligible/excluded candidates skip the roll; RNG draws = 1 drop roll + one roll per eligible candidate processed until the limit
- Model: Lisvus reference plan transcribed into vectors: guard cases (killerKind/level/guards) plus 8 plan cases with explicit killerKind=npc, level=20 and explicit unit-roll lists covering drop-roll miss, 70/25/5 item chances, 3-item stop, ineligible skip and RNG draw order; crossCheck replays an independent plan loop. No Lean model yet because RNG sampling and the full D2 item exclusion taxonomy are not modelled.
- C4 authority: C4/Lisvus onDieDropItem and Rates.properties PlayerRateDrop*/PlayerDropLimit defaults > pre-cutover L2Solo JS (which lacks the non-karma branch)
- Semantic owner: l2-server death item-drop path + l2-cold-world-core pk_drop (karma branch) + D2 item taxonomy for exclusions; row owner: cov-d1d8
- Public citations: `lisvus-pc-death`, `lisvus-rates-properties`, `lisvus-pvp-properties`, `l2solo-js-pk-drop-policy`, `l2solo-js-die`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/npc-death-drop.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/death.rs::apply_pk_death_drop`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/PkDropPolicy.js`, `src/GameServer/Actor/Generics/Die.js`; symbols `enabled`, `rollPlan`, `die`
- Data audit: Vectors pin Lisvus defaults (PlayerRateDrop=5, item=70, equip=25, weapon=5, limit=3), guards (level 4 vs 5, mutual war, festival, lucky-vs-raid, GM, PvP-zone-playable-killer, player-killer karma branch, no killer), item chance classes (unequipped 70 with hit 0.1 and miss 0.7; equipped armor 25 with hit 0.2; equipped weapon 5 with hit 0.04 and miss 0.05), 3-item stop (5 candidates -> 3 dropped, 4 draws), ineligible candidate (item 57) skipping a roll (2 draws for 2 candidates), and RNG draw order (drop roll 0.7 misses; one drop roll then per-candidate rolls). All plan cases specify killerKind=npc and level=20; crossCheck replays an independent plan loop and asserts branch/dropRollHit/dropped/rngDraws.
- Gap status: `open` - Neither pre-cutover JS (PkDropPolicy/Die) nor native death.rs implements the C4/Lisvus non-karma NPC-killer drop branch; only the karma branch exists (pk_drop.rs + death.rs apply_pk_death_drop). Reference plan vectors (guards, chance classes, 3-item limit, ineligible skip, draw order) are non-vacuous and cross-checked by an independent plan replay; runtime PK item metadata hardcodes is_shadow/is_hero/is_newbie/pet_locked=false, so a faithful branch also needs D2 non-droppable/pet-lock taxonomy. Recorded as deferred in gap-report G-12 and tracked in issue 342; not silently added.
- Issue: [#342](https://github.com/TON14/L2Solo/issues/342)
- Cross domains: D2, D5
- Plan: Decide whether L2Solo should implement the C4/Lisvus non-karma NPC-killer drop branch or record it as a documented divergence. If implemented: add a pure planner in l2-cold-world-core with the guard/chance/limit/RNG-order vectors, add D2 item exclusion taxonomy metadata, wire it after the karma branch in death.rs with runtime tests, and keep the karma branch order unchanged.

##### `quest.state_machine` - Quest state machine, compare-and-swap transitions and repeatable/abandon exits

- Rule mapping: registry rule `quest.state_machine`
- Area: Quest rewards and progression state
- In scope: yes
- Formula: apply(cur, expected, nextStatus, nextVars) = if cur = expected then state := nextStatus, revision := cur.revision + 1, variables := nextVars else no-op; exit(repeatable=true) -> created + variables {}; exit(false) -> completed; canStart = status != completed; save writes only when loaded actor id = session actor id
- Model: C4Spec/QuestState.lean QuestState/applyCas/exitQuest/canStart model: CAS match/mismatch, revision increment, repeatable/non-repeatable exit, completed-no-restart; exit/save vectors replayed against real QuestState.js; persistence CAS is runtime-tested.
- C4 authority: Pre-cutover L2Solo JS QuestState/QuestStep/Database CAS at commit b7df731ac > native l2-quest-core + persistence apply_quest_step
- Semantic owner: l2-quest-core declarative state + l2-server quest runtime/persistence; row owner: cov-d1d8
- Public citations: `l2solo-js-quest-state`, `l2solo-js-quest-step`, `l2solo-js-quest-service`, `l2solo-js-database`, `l2solo-rust-quest-declarative`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/QuestState.lean`; status `proven`; theorems `C4Spec.Proofs.QuestState.applyCas_match`, `C4Spec.Proofs.QuestState.applyCas_mismatch`, `C4Spec.Proofs.QuestState.applyCas_revision_succ`, `C4Spec.Proofs.QuestState.applyCas_some_status`, `C4Spec.Proofs.QuestState.applyCas_some_variables`, `C4Spec.Proofs.QuestState.exitQuest_repeatable_status`, `C4Spec.Proofs.QuestState.exitQuest_repeatable_variables`, `C4Spec.Proofs.QuestState.exitQuest_nonrepeatable_status`, `C4Spec.Proofs.QuestState.exitQuest_nonrepeatable_variables`, `C4Spec.Proofs.QuestState.exitQuest_repeatable_revision`, `C4Spec.Proofs.QuestState.canStart_created`, `C4Spec.Proofs.QuestState.canStart_started`, `C4Spec.Proofs.QuestState.canStart_completed`, `C4Spec.Proofs.QuestState.canStart_iff`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/quest-state.json`
- Rust implementation: pureCore: `crates/l2-quest-core/src/declarative.rs::QuestStatus`, `crates/l2-quest-core/src/declarative.rs::QuestStepSpec`; runtime: `crates/l2-server/src/game_server/quests.rs::execute_quest_outcome`, `crates/l2-server/src/game_server/quests.rs::ensure_quests_loaded`, `crates/l2-server/src/persistence.rs::apply_quest_step`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Quest/QuestState.js`, `src/GameServer/Quest/QuestStep.js`, `src/GameServer/Quest/QuestService.js`, `src/Database.js`; symbols `QuestState`, `exit`, `setState`, `save`, `apply`
- Data audit: Vectors pin CAS match and state/variables/revision mismatches, revision 3->4, repeatable reset, non-repeatable completion with kept variables, abandon keeping receipt variables, completed-not-restartable, and stale-character save drop (replayed against real QuestState.js).
- Gap status: `partial` - Native has CAS state/variables, repeatable exit/abort and per-actor loading with tests for the registered beginner/low-level declarative quests. Quest runtime breadth is open: only 41 of 164 pre-cutover active quests are registered (#327), scripted/mid/second-profession/clan quests are incomplete (#292), and QuestStepSpec lacks pk (Q422) and removeRecipes (Q216/Q221).
- Issue: [#327](https://github.com/TON14/L2Solo/issues/327)
- Cross domains: D7, D5

##### `quest.item_rewards` - Quest item give/take exactness, trial-weapon exception, capacity check and questDrop invariant

- Rule mapping: registry rule `quest.item_rewards`
- Area: Quest rewards and progression state
- In scope: yes
- Formula: give: stackable -> 1 row x amount, else amount rows x 1 (exact total); take: ok iff take <= held unequipped, remaining = held - take; equipped take allowed only when selfId == trialWeaponFor(questId) (Q212->3027, Q218->3026, Q224->3028, Q229->3029); capacityAdmits iff needed <= freeSlots; objectiveQuantity = authored * questDropRate (questDropRate = 1)
- Model: C4Spec/QuestState.lean givePlan/takeHeld/trialWeaponFor/takeItemEligible/capacityAdmits/objectiveQuantity model with exact amount, take conservation, per-quest trial mapping, capacity and questDrop=1 proofs; runtime inventory/DB and packet behavior tested-only.
- C4 authority: Pre-cutover L2Solo QuestStep/Database/RecipeFieldContract item semantics at commit b7df731ac > native l2-quest-core/persistence
- Semantic owner: l2-quest-core declarative item plans + l2-server quest inventory/persistence paths; row owner: cov-d1d8
- Public citations: `l2solo-js-quest-step`, `l2solo-js-quest-service`, `l2solo-js-database`, `l2solo-rust-quest-declarative`, `l2solo-js-progression-rates`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/QuestState.lean`; status `proven`; theorems `C4Spec.Proofs.QuestState.questDropRate_eq`, `C4Spec.Proofs.QuestState.objectiveQuantity_eq`, `C4Spec.Proofs.QuestState.givePlan_total`, `C4Spec.Proofs.QuestState.givePlan_stackable`, `C4Spec.Proofs.QuestState.givePlan_nonstackable`, `C4Spec.Proofs.QuestState.takeHeld_some_iff`, `C4Spec.Proofs.QuestState.takeHeld_conservation`, `C4Spec.Proofs.QuestState.takeHeld_refuse`, `C4Spec.Proofs.QuestState.takeHeld_ok`, `C4Spec.Proofs.QuestState.trialWeaponFor_212`, `C4Spec.Proofs.QuestState.trialWeaponFor_218`, `C4Spec.Proofs.QuestState.trialWeaponFor_224`, `C4Spec.Proofs.QuestState.trialWeaponFor_229`, `C4Spec.Proofs.QuestState.takeItemEligible_unequipped`, `C4Spec.Proofs.QuestState.takeItemEligible_equipped`, `C4Spec.Proofs.QuestState.takeItemEligible_trial_equipped_212`, `C4Spec.Proofs.QuestState.takeItemEligible_trial_equipped_218`, `C4Spec.Proofs.QuestState.takeItemEligible_trial_mismatch`, `C4Spec.Proofs.QuestState.takeItemEligible_equipped_non_trial`, `C4Spec.Proofs.QuestState.capacityAdmits_iff`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/quest-state.json`
- Rust implementation: pureCore: `crates/l2-quest-core/src/declarative.rs::QuestStepSpec`; runtime: `crates/l2-server/src/game_server/quests.rs::execute_quest_outcome`, `crates/l2-server/src/game_server/quests.rs::transmit_item_received`, `crates/l2-server/src/persistence.rs::apply_quest_step`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Quest/QuestStep.js`, `src/GameServer/Quest/QuestService.js`, `src/Database.js`, `src/GameServer/ProgressionRates.js`; symbols `apply`, `heldItems`, `abandon`, `questDrop`, `applyQuestStep`
- Data audit: Vectors pin stackable vs non-stackable give shapes (5 -> one row of 5 vs five rows of 1), exact take/refusal boundaries (10-4, 4-4, 3-4 refusal), per-quest trial mapping (equipped 3027 allowed for Q212; 3026 for Q218; 3027 denied for Q218; 3026 denied for Q212; non-trial equipped 10 denied; unequipped always allowed), capacity boundary (2 free / 3 needed refused, 3/3 admitted) and questDrop=1 objective quantity.
- Gap status: `partial` - Native gives/takes and stackable rows match; native take queries only unequipped items (per-quest trial weapon exception Q212/Q218/Q224/Q229 absent); apply_quest_step has no capacity check; QuestStepSpec lacks pk (Q422) and removeRecipes (Q216/Q221), and native has no recipe removal in steps. questDrop=1 holds by construction (no quest drop scaling). Item receipt console texts (Adena 52, count>1 53, count=1 54) are runtime-tested.
- Issue: [#292](https://github.com/TON14/L2Solo/issues/292)
- Cross domains: D2, D7

##### `quest.kill_credit` - Quest kill-credit delivery, height/range eligibility and partyKillCredit rewarded-set filter

- Rule mapping: registry rule `quest.kill_credit`
- Area: Quest rewards and progression state
- In scope: yes
- Formula: recipient: ownerId=0 -> killer; owner participant eligible (same floor) -> owner; else killer==owner alive -> owner; else none. party member eligible iff alive && inWorld && !leaving && !isBot(party credit) && distance <= 2500 && |z - npc.z| <= 400. delivery: rewarded = eligible && (exp>0 || sp>0); member receives quest iff rewarded || !quest.partyKillCredit
- Model: C4Spec/Eligibility.lean partyQuestEligible/withinQuestHeight/partyKillCreditRecipient/questSpawnRecipient predicates with proofs; vectors pin height 400/401, range 2500/2501, bot exclusion and the eligible-only rewarded set delivery (rewardedIds contains only eligible members with exp > 0 or sp > 0) and zero-rate kills.
- C4 authority: Pre-cutover L2Solo JS NpcDied/QuestService kill-credit semantics at commit b7df731ac > native kill_rewards/party_rewards/quests
- Semantic owner: l2-server kill_rewards/party_rewards/quests quest-credit paths + l2-quest-core quest definitions; row owner: cov-d1d8
- Public citations: `l2solo-js-npc-died`, `l2solo-js-quest-service`, `l2solo-js-quest-step`, `l2solo-js-declarative-quest`, `lisvus-attackable`, `lisvus-party`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Eligibility.lean`; status `proven`; theorems `C4Spec.Proofs.Eligibility.withinQuestHeight_at_limit`, `C4Spec.Proofs.Eligibility.withinQuestHeight_beyond_limit`, `C4Spec.Proofs.Eligibility.withinQuestHeight_negative_at_limit`, `C4Spec.Proofs.Eligibility.withinQuestHeight_negative_beyond`, `C4Spec.Proofs.Eligibility.withinQuestHeight_nonzero_npc`, `C4Spec.Proofs.Eligibility.partyQuestEligible_iff`, `C4Spec.Proofs.Eligibility.partyQuestEligible_excludes_bot`, `C4Spec.Proofs.Eligibility.partyQuestEligible_excludes_out_of_height`, `C4Spec.Proofs.Eligibility.partyKillCreditRecipient_iff`, `C4Spec.Proofs.Eligibility.partyKillCreditRecipient_rewarded`, `C4Spec.Proofs.Eligibility.partyKillCreditRecipient_unrewarded_non_party`, `C4Spec.Proofs.Eligibility.partyKillCreditRecipient_unrewarded_party`, `C4Spec.Proofs.Eligibility.questSpawnRecipient_ordinary_kill`, `C4Spec.Proofs.Eligibility.questSpawnRecipient_owner_participant`, `C4Spec.Proofs.Eligibility.questSpawnRecipient_killer_owner`, `C4Spec.Proofs.Eligibility.questSpawnRecipient_none_unowned_absent`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/quest-kill-credit.json`
- Rust implementation: pureCore: `crates/l2-party-core/src/shares.rs::PARTY_REWARD_RADIUS`, `crates/l2-party-core/src/shares.rs::PARTY_QUEST_MAX_HEIGHT_DIFFERENCE`; runtime: `crates/l2-server/src/game_server/kill_rewards.rs::on_npc_killed`, `crates/l2-server/src/game_server/party_rewards.rs::party_quest_recipients`, `crates/l2-server/src/game_server/quests.rs::on_npc_kill`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Actor/Generics/NpcDied.js`, `src/GameServer/Quest/QuestService.js`, `src/GameServer/Quest/QuestStep.js`, `src/GameServer/Quest/DeclarativeQuest.js`; symbols `questRecipient`, `withinQuestHeight`, `onKill`, `onPartyKill`, `isEligiblePartyMember`, `partyKillCredit`
- Data audit: Vectors pin quest-spawn owner recipient precedence (eligible owner participant, height 400 boundary, killer-is-owner, dead/absent owner), member eligibility (2500/400 boundaries, dead, leaving, bot excluded), eligible-only rewarded-set delivery (rewardedIds contains only eligible members with exp > 0 or sp > 0; rewarded members get all quests; zero-rate member gets only non-partyKillCredit; bot/out-of-range/dead excluded and never in rewardedIds) and zero-rate kills.
- Gap status: `partial` - Native delivers party quest credit through party_quest_recipients (alive, in-world, within 2500 and |z| <= 400) and on_npc_kill; it does not implement the rewarded-set/partyKillCredit filter (#298), questSpawn owner precedence, bot-session exclusion or onPartyKill; party-flagged quests also get onKill. Quest runtime breadth is #327/#292.
- Issue: [#298](https://github.com/TON14/L2Solo/issues/298)
- Cross domains: D7, D5

##### `quest.beginner_reward_policy` - Beginner shot reward policy, eligibility, receipt counter and new-character flag

- Rule mapping: registry rule `quest.beginner_reward_policy`
- Area: Quest rewards and progression state
- In scope: yes
- Formula: eligible = always || flag==1 || (grant && flag==-1); plan = eligible && received < threshold ? (mage ? 5790 : 5789, received+1) : none, where mage = is_mage(classId, race, orcUsesSoulshots); newbieFlagForNewCharacter(always)=1 else (existing==0 ? 1 : 0)
- Model: C4Spec/QuestState.lean newbieEligible/beginnerPlan/newbieFlagForNewCharacter finite decision model (9 policy x flag rows, receipt threshold, mage/soulshot item, new-character flag); vectors use the mage boolean and do not cover the class/race/Orc mapping (native is_mage, native-tested); native pure beginner_reward.rs matches.
- C4 authority: No C4 numeric authority: L2Solo configuration policy (General.newbieRewardPolicy); pre-cutover JS BeginnerReward/QuestNative and native beginner_reward.rs are the reference
- Semantic owner: l2-quest-core beginner_reward pure policy + l2-server quest/newbie receipt paths; row owner: cov-d1d8
- Public citations: `l2solo-js-beginner-reward`, `l2solo-js-quest-native`, `l2solo-js-quest-step`, `l2solo-rust-quest-beginner`, `l2solo-rust-quest-declarative`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/QuestState.lean`; status `proven`; theorems `C4Spec.Proofs.QuestState.newbieEligible_strict_eligible`, `C4Spec.Proofs.QuestState.newbieEligible_strict_not`, `C4Spec.Proofs.QuestState.newbieEligible_strict_unknown`, `C4Spec.Proofs.QuestState.newbieEligible_grant_eligible`, `C4Spec.Proofs.QuestState.newbieEligible_grant_not`, `C4Spec.Proofs.QuestState.newbieEligible_grant_unknown`, `C4Spec.Proofs.QuestState.newbieEligible_always`, `C4Spec.Proofs.QuestState.beginnerPlan_ineligible`, `C4Spec.Proofs.QuestState.beginnerPlan_threshold`, `C4Spec.Proofs.QuestState.beginnerPlan_grant`, `C4Spec.Proofs.QuestState.beginnerPlan_mage_item`, `C4Spec.Proofs.QuestState.beginnerPlan_soulshot_item`, `C4Spec.Proofs.QuestState.newbieFlagForNewCharacter_always`, `C4Spec.Proofs.QuestState.newbieFlagForNewCharacter_zero`, `C4Spec.Proofs.QuestState.newbieFlagForNewCharacter_existing_strict`, `C4Spec.Proofs.QuestState.newbieFlagForNewCharacter_existing_grant`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/quest-beginner-policy.json`
- Rust implementation: pureCore: `crates/l2-quest-core/src/beginner_reward.rs::is_eligible`, `crates/l2-quest-core/src/beginner_reward.rs::plan`, `crates/l2-quest-core/src/beginner_reward.rs::flag_for_new_character`, `crates/l2-quest-core/src/beginner_reward.rs::NewbiePolicy`; runtime: `crates/l2-server/src/game_server/quests.rs::build_actor_context`, `crates/l2-server/src/persistence.rs::apply_quest_step`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Quest/BeginnerReward.js`, `src/GameServer/Quest/QuestStep.js`, `src/QuestNative.js`; symbols `policy`, `isEligible`, `isMage`, `plan`, `flagForNewCharacter`
- Data audit: Vectors pin the 3 policies x 3 flags eligibility table, receipt counter behavior (0->1, threshold reached -> no grant, ineligible -> none), mage vs soulshot item ids (5790 vs 5789), and new-character flags for existing counts 0/1/5. The class/race -> mage mapping including the Orc orc_uses_soulshots branch is covered by native beginner_reward unit tests, not by these vector inputs.
- Gap status: `closed` - Native pure policy (is_eligible/plan/flag_for_new_character) matches pre-cutover JS; receipt counter is committed atomically with the quest step and items in persistence (CAS on the receipt); is_mage class/race/Orc branch is covered by native unit tests. No known divergence.
- Issue: none
- Cross domains: D7

##### `quest.clan_sp_reward` - Clan quest SP rewards (Q501/Q503) and clan-level SP spend

- Rule mapping: registry rule `quest.clan_sp_reward`
- Area: Quest rewards and progression state
- In scope: yes
- Formula: Q501: spAfter = sp + floor(120000 * questSpRate); Q503: spAfter = sp + round(250000 * questSpRate); exp = 0; expMul never applied; questSpRate = preset * (questSpRate ?? questRewardRate)
- Model: C4Spec/Sp.lean allianceSpReward/ambitionSpReward + clanAllianceSpReward (floor)/clanAmbitionSpReward (round)/addClanQuestSp model with constants, monotonicity, zero-rate and additive proofs; native pure constants audited in crossCheck.
- C4 authority: Pre-cutover L2Solo JS Q501/Q503 clan quest reward logic at commit b7df731ac > native l2-clan-core constants (handlers absent)
- Semantic owner: l2-clan-core Q501/Q503 pure constants + missing clan quest runtime handlers (l2-server quests/Clan); row owner: cov-d1d8
- Public citations: `l2solo-js-clan-alliance-service`, `l2solo-js-clan-ambition-service`, `l2solo-js-clan-alliance-repository`, `l2solo-js-clan-bypass`, `l2solo-js-progression-rates`, `l2solo-js-quest-service`, `lisvus-rates-properties`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Sp.lean`; status `proven`; theorems `C4Spec.Proofs.Sp.allianceSpReward_eq`, `C4Spec.Proofs.Sp.ambitionSpReward_eq`, `C4Spec.Proofs.Sp.clanAllianceSpReward_one`, `C4Spec.Proofs.Sp.clanAmbitionSpReward_one`, `C4Spec.Proofs.Sp.clanAllianceSpReward_zero_rate`, `C4Spec.Proofs.Sp.clanAmbitionSpReward_zero_rate`, `C4Spec.Proofs.Sp.clanAllianceSpReward_mono`, `C4Spec.Proofs.Sp.clanAmbitionSpReward_mono`, `C4Spec.Proofs.Sp.addClanQuestSp_eq`, `C4Spec.Proofs.Sp.addClanQuestSp_ge_sp`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/quest-clan-sp.json`
- Rust implementation: pureCore: `crates/l2-clan-core/src/clan_rules_ext.rs::ALLIANCE_SP_REWARD`, `crates/l2-clan-core/src/clan_rules_ext.rs::AMBITION_SP_REWARD`; runtime: `crates/l2-server/src/game_server/quests.rs::QuestRegistry`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Clan/ClanAllianceService.js`, `src/GameServer/Clan/ClanAllianceRepository.js`, `src/GameServer/Clan/ClanAmbitionService.js`, `src/GameServer/World/Generics/NpcBypasses/Clan.js`, `src/GameServer/ProgressionRates.js`; symbols `rewardSp`, `transitionClanAlliance`, `spendLevelCost`, `questSp`
- Data audit: Vectors pin constants 120000/250000 (cross-checked against crates/l2-clan-core/src/clan_rules_ext.rs), Q501 floor vs Q503 round for rates 0/0.5/1/1.25/1.5/2.5/3/10, additive SP (spBefore + reward), no EXP and no expMul; Q501 takes 3873/gives 3874.
- Gap status: `open` - Native does not register Q501/Q503 handlers; clan quest SP rewards and clan-level SP spend are absent from the runtime (#292, quest breadth #327). Pure constants exist in l2-clan-core (ALLIANCE_SP_REWARD=120000, AMBITION_SP_REWARD=250000) and vectors/models are ready. Q501 in JS adds floor(rewardSp) through the repository (not setSp); Q503 adds rounded rewardSp.
- Issue: [#292](https://github.com/TON14/L2Solo/issues/292)
- Cross domains: D6, D7
- Plan: When the second-profession/clan quest port (#292) runs, add Q501/Q503 handlers and clan-level SP spend: Q501 additive floor(120000*questSpRate) on finish, Q503 additive round(250000*questSpRate), both with no EXP/expMul, persisted SP and ConsoleText 95/status update; add runtime tests for rates/rounding.

##### `pet.owner_share` - Pet owner-share EXP/SP split and servitor penalty on the owner share

- Rule mapping: registry rule `pet.owner_share`
- Area: Pet and servitor reward shares
- In scope: yes
- Formula: effectiveShare = (pet alive && !expired && owner !mounted) ? ownerShare : 0; petExpBase = exp*effectiveShare; petSpBase = sp*effectiveShare; ownerExpBase = exp*(1-effectiveShare)*(1-servitorPenalty); ownerSpBase = sp*(1-effectiveShare)
- Model: C4Spec/Pet.lean ownerSharePct/owner-share split bases (zero/one/ten-percent/Sin-Eater, dead/expired/mounted, servitor penalty) with exact-rational proofs; data share table and f64 award rounding pinned by vectors.
- C4 authority: Pre-cutover L2Solo JS PetRules/PetRuntime/NpcDied at commit b7df731ac > native l2-cold-world-core rewards/party queues (no hot pet/summon reward domain yet); C4/Lisvus L2PetInstance/PcStat owner-share and death rules are reference cross-checks
- Semantic owner: D1 owns pet/servitor reward formulas; missing hot pet/summon domain is D3 / issue #322; row owner: cov-d1d8
- Public citations: `l2solo-js-pet-rules`, `l2solo-js-pet-runtime`, `l2solo-js-pet-stats-data`, `l2solo-js-npc-died`, `lisvus-pet-instance`, `lisvus-pcstat`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Pet.lean`; status `proven`; theorems `C4Spec.Proofs.Pet.ownerShare_buffalo`, `C4Spec.Proofs.Pet.ownerShare_cougar`, `C4Spec.Proofs.Pet.ownerShare_kookaburra`, `C4Spec.Proofs.Pet.ownerShare_sin_eater`, `C4Spec.Proofs.Pet.ownerShare_other`, `C4Spec.Proofs.Pet.ownerShare_ten_percent_bounds`, `C4Spec.Proofs.Pet.ownerShare_sin_eater_bounds`, `C4Spec.Proofs.Pet.petOwnerAwardExpBase_zero`, `C4Spec.Proofs.Pet.petOwnerAwardExpBase_one`, `C4Spec.Proofs.Pet.petOwnerAwardSpBase_zero`, `C4Spec.Proofs.Pet.petOwnerAwardSpBase_one`, `C4Spec.Proofs.Pet.ownerAwardExpBase_zero_share`, `C4Spec.Proofs.Pet.ownerAwardExpBase_full_share`, `C4Spec.Proofs.Pet.ownerAwardExpBase_no_penalty`, `C4Spec.Proofs.Pet.ownerAwardSpBase_zero_share`, `C4Spec.Proofs.Pet.ownerAwardSpBase_full_share`, `C4Spec.Proofs.Pet.ownerAwardExpBase_nonneg`, `C4Spec.Proofs.Pet.ownerAwardSpBase_nonneg`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/pet-rewards.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/summon.rs::SummonState`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Pets/PetRules.js`, `src/GameServer/Pets/PetRuntime.js`, `src/GameServer/Actor/Generics/NpcDied.js`, `data/Pets/c4-stats.json`; symbols `TYPES`, `ownerShare`, `levelPenalty`, `deathLoss`, `levelFor`, `clamp`, `POLICY`, `award`, `recordDamage`, `rewardDamage`, `revive`, `die`
- Data audit: Vectors pin the ownerShare table for all 12 pet npc ids (0.1 for 12780/12782/12781, 1 for 12564, 0 otherwise; control-item mapping 6648/6649/6650/4425), dead/expired/mounted exclusion, share 0/0.1/1 splits and servitor penalty 0.15; ownerShare cross-checked against real PetRules.TYPES.
- Gap status: `open` - No hot pet domain exists in native l2-server (pet control items and pet state are absent; SummonState is servitor-only with no exp/share fields); NpcDied owner-share hooks are unimplemented (G-05, issue #322). The ownerShare 0/0.1/1 data is from pre-cutover L2Solo pet data and Lisvus PcStat.addExpAndSp; public pet-data citations are recorded in citations.json.
- Issue: [#322](https://github.com/TON14/L2Solo/issues/322)
- Cross domains: D3, D2
- Plan: When the hot pet/summon domain lands (#322), add the owner-share split to the kill reward pipeline using the C4Spec model and vectors, persist pet exp/sp/level, and add runtime tests for share 0/0.1/1, dead/mounted/expired pets and servitor penalty composition.

##### `pet.damage_share` - Pet damage-share accumulation, remaining-share multiplier and skipped-pet consumption

- Rule mapping: registry rule `pet.damage_share`
- Area: Pet and servitor reward shares
- In scope: yes
- Formula: effective = max(0, min(damage, recordedHp)); share = min(1 - used, effective / npcMaxHp); used += share; skip = distance > 2500 || ownerShare > 0; if !skip: petBase += (exp,sp)*share*levelPenalty; remaining = max(0, 1 - used); partyBase = (adjustedExp, baseSp) * remaining
- Model: C4Spec/Pet.lean damageShare/damageShareStep/remainingShare/partyBaseExp/partyBaseSp model: used monotonic, capped at 1, remaining = max(0,1-used), skipped pets still consume share; vectors pin multi-pet, overkill, distance and rewardDamage ownerShare-skip cases; recordDamage summon/pet-data guards are not modeled or vector-pinned.
- C4 authority: Pre-cutover L2Solo JS PetRules/PetRuntime/NpcDied at commit b7df731ac > native l2-cold-world-core rewards/party queues (no hot pet/summon reward domain yet); C4/Lisvus L2PetInstance/PcStat owner-share and death rules are reference cross-checks
- Semantic owner: D1 owns pet/servitor reward formulas; missing hot pet/summon domain is D3 / issue #322; row owner: cov-d1d8
- Public citations: `l2solo-js-pet-rules`, `l2solo-js-pet-runtime`, `l2solo-js-pet-stats-data`, `l2solo-js-npc-died`, `lisvus-pet-instance`, `lisvus-pcstat`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Pet.lean`; status `proven`; theorems `C4Spec.Proofs.Pet.damageShareStep_used_ge`, `C4Spec.Proofs.Pet.damageShareStep_used_le_one`, `C4Spec.Proofs.Pet.damageShareStep_exhausts`, `C4Spec.Proofs.Pet.damageShareStep_share_eq`, `C4Spec.Proofs.Pet.remainingShare_nonneg`, `C4Spec.Proofs.Pet.remainingShare_eq_of_le_one`, `C4Spec.Proofs.Pet.remainingShare_zero_of_ge_one`, `C4Spec.Proofs.Pet.remainingShare_one_of_zero`, `C4Spec.Proofs.Pet.partyBaseExp_eq`, `C4Spec.Proofs.Pet.partyBaseSp_eq`, `C4Spec.Proofs.Pet.partyBaseExp_zero_remaining`, `C4Spec.Proofs.Pet.partyBaseExp_one_remaining`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/pet-rewards.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/summon.rs::SummonState`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Pets/PetRules.js`, `src/GameServer/Pets/PetRuntime.js`, `src/GameServer/Actor/Generics/NpcDied.js`, `data/Pets/c4-stats.json`; symbols `TYPES`, `ownerShare`, `levelPenalty`, `deathLoss`, `levelFor`, `clamp`, `POLICY`, `award`, `recordDamage`, `rewardDamage`, `revive`, `die`
- Data audit: Vectors pin single-pet 10%, two-pet 60%+60% used cap, overkill clamp by recorded HP, zero damage, rewardDamage skip at distance 2501 consuming share while 2500 does not, rewardDamage skip for an ownerShare pet consuming share, level penalty diff 6 multiplying pet EXP/SP and npc max HP zero guard. recordDamage summon/non-pet-source guards and ownerShare exclusion at record time are not vector-pinned.
- Gap status: `open` - Native has no pet damage map, pet combat domain or rewardDamage path (G-05, issue #322); the L2Solo damage-share model also differs from Lisvus damage-over-total-HP distribution and is an L2Solo reference policy, not a C4 proof.
- Issue: [#322](https://github.com/TON14/L2Solo/issues/322)
- Cross domains: D3
- Plan: Implement pet damage recording and rewardDamage as a pure function with the C4Spec model/vectors before wiring pet combat; verify recordDamage HP timing from combat call sites and record the model divergence in the gap report.

##### `pet.level_penalty` - Pet damage-share level penalty table

- Rule mapping: registry rule `pet.level_penalty`
- Area: Pet and servitor reward shares
- In scope: yes
- Formula: penalty = diff > 8 ? 0 : diff > 5 ? 1 - diff/10 : 1, where diff = petLevel - mobLevel
- Model: C4Spec/Pet.lean levelPenalty if-ladder with proofs for diff <= 5 -> 1, diff 6/7/8/9/20 and negative diff values; vectors cross-check real PetRules.levelPenalty.
- C4 authority: L2Solo pre-cutover JS PetRules.levelPenalty approximation at commit b7df731ac > Lisvus/C4 level-gap reference divergence (not a C4 proof)
- Semantic owner: D1 owns pet/servitor reward formulas; missing hot pet/summon domain is D3 / issue #322; row owner: cov-d1d8
- Public citations: `l2solo-js-pet-rules`, `l2solo-js-pet-runtime`, `l2solo-js-pet-stats-data`, `l2solo-js-npc-died`, `lisvus-pet-instance`, `lisvus-pcstat`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Pet.lean`; status `proven`; theorems `C4Spec.Proofs.Pet.levelPenalty_diff_le_five`, `C4Spec.Proofs.Pet.levelPenalty_45_40`, `C4Spec.Proofs.Pet.levelPenalty_46_40`, `C4Spec.Proofs.Pet.levelPenalty_47_40`, `C4Spec.Proofs.Pet.levelPenalty_48_40`, `C4Spec.Proofs.Pet.levelPenalty_49_40`, `C4Spec.Proofs.Pet.levelPenalty_70_40`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/pet-rewards.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/summon.rs::SummonState`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Pets/PetRules.js`, `src/GameServer/Pets/PetRuntime.js`, `src/GameServer/Actor/Generics/NpcDied.js`; symbols `TYPES`, `ownerShare`, `levelPenalty`, `deathLoss`, `levelFor`, `clamp`, `POLICY`, `award`, `recordDamage`, `rewardDamage`, `revive`, `die`
- Data audit: Vectors pin diffs -10/0/5/6/7/8/9/20: 40-40=1, 46-40=0.4, 47-40=0.3, 48-40=0.2, 49-40=0, 30-40=1, 1-80=1, 80-1=0; cross-checked against real PetRules.levelPenalty.
- Gap status: `open` - Pure formula pinned and cross-checked; runtime pet damage-share award does not exist (G-05, issue #322). The table is L2Solo-specific and not claimed as C4-canonical.
- Issue: [#322](https://github.com/TON14/L2Solo/issues/322)
- Cross domains: D3
- Plan: Keep the table as the L2Solo pet-share policy or align pet/servitor rewards with C4 summon penalty/level rules when the pet domain lands (#322); re-check the divergence record at that time.

##### `pet.xp_rates_and_caps` - Pet EXP/SP rate scaling, caps, level scan and award preconditions

- Rule mapping: registry rule `pet.xp_rates_and_caps`
- Area: Pet and servitor reward shares
- In scope: yes
- Formula: expAfter = min(stats(npcId,81).exp - 1, exp + max(0, round(exp * expRate))); spAfter = min(2147483647, sp + max(0, round(sp * spRate))); level = max{lv <= 80 : stats(npcId,lv).exp <= expAfter}; gainCondition = !evolving && !dead && !expired && ownerOwnsPet && !ownerMounted
- Model: C4Spec/Pet.lean petAwardExp/petAwardSp cap model plus data-driven level scan vectors (12077/12780/12564 boundaries) and preconditions; f64 rounding and c4-stats table pinned by vectors.
- C4 authority: Pre-cutover L2Solo JS PetRules/PetRuntime/NpcDied at commit b7df731ac > native l2-cold-world-core rewards/party queues (no hot pet/summon reward domain yet); C4/Lisvus L2PetInstance/PcStat owner-share and death rules are reference cross-checks
- Semantic owner: D1 owns pet/servitor reward formulas; missing hot pet/summon domain is D3 / issue #322; row owner: cov-d1d8
- Public citations: `l2solo-js-pet-rules`, `l2solo-js-pet-runtime`, `l2solo-js-pet-stats-data`, `l2solo-js-npc-died`, `lisvus-pet-instance`, `lisvus-pcstat`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Pet.lean`; status `proven`; theorems `C4Spec.Proofs.Pet.maxLevel_eq`, `C4Spec.Proofs.Pet.corpseMs_eq`, `C4Spec.Proofs.Pet.petAwardExp_le_cap`, `C4Spec.Proofs.Pet.petAwardExp_cap_zero`, `C4Spec.Proofs.Pet.petAwardExp_ge_exp`, `C4Spec.Proofs.Pet.petAwardSp_le_cap`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/pet-rewards.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/summon.rs::SummonState`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Pets/PetRules.js`, `src/GameServer/Pets/PetRuntime.js`, `src/GameServer/Actor/Generics/NpcDied.js`, `data/Pets/c4-stats.json`; symbols `TYPES`, `ownerShare`, `levelPenalty`, `deathLoss`, `levelFor`, `clamp`, `POLICY`, `award`, `recordDamage`, `rewardDamage`, `revive`, `die`
- Data audit: c4-stats audit: 972 rows, 12 pet npc ids, each with levels 1..81 (81 = max-exp sentinel); vectors pin maxExp = stats(npcId,81).exp - 1 with sentinel checks for 12077/12780/12564, level boundaries 12077 636/635/798 and 12780 125000/125001, SP clamp at 2147483647, rate scaling 2x/3x, half-tie 5*0.5 -> 3, zero/negative rate no-loss; level scan cross-checked against real PetRules.levelFor.
- Gap status: `open` - Native has no pet exp/sp/level model, pet control items or pet state (SummonState is servitor-only; G-05, issue #322). The pure formula and data caps are pinned; runtime award preconditions (evolving/dead/expired/owner-mounted) are reference conditions not yet reachable natively.
- Issue: [#322](https://github.com/TON14/L2Solo/issues/322)
- Cross domains: D3, D2
- Plan: Implement pet award in the hot pet/summon domain using the C4Spec caps/level model and vectors; persist pet exp/sp/level in control-item pet state; test caps, level boundaries and preconditions (#322).

##### `pet.death_loss` - Pet death EXP loss and revive restoration (with C4 zone exemption)

- Rule mapping: registry rule `pet.death_loss`
- Area: Pet and servitor reward shares
- In scope: yes
- Formula: zoneExempt = pvpZone || siegeZone; loss = zoneExempt ? 0 : round(delta(level) * (6.5 - 0.07*level) / 100); lostExp = min(expBefore, loss); expAfter = expBefore - lostExp; reviveRestored = round(lostExp * clamp(recovery,0,100) / 100); expAfterRevive = expAfter + reviveRestored
- Model: C4Spec/Pet.lean deathLoss/expAfterDeathLoss/reviveRestored model with proofs for zero delta, level-1 delta 636 -> 41, loss >= current EXP clamp, zero recovery, recovery 100 identity and zero lost EXP; 80-level audit for 12077 plus 12780/12564 samples and C4 zone exemption pinned by vectors; corpseMs=1200000 is a model constant (expiry timer not vector-pinned).
- C4 authority: C4/Lisvus L2PetInstance.deathPenalty/restoreExp zone-guarded death loss > pre-cutover L2Solo JS PetRules.deathLoss/PetRuntime.die (which applies loss unconditionally)
- Semantic owner: D1 owns pet/servitor reward formulas; missing hot pet/summon domain is D3 / issue #322; row owner: cov-d1d8
- Public citations: `l2solo-js-pet-rules`, `l2solo-js-pet-runtime`, `l2solo-js-pet-stats-data`, `l2solo-js-npc-died`, `lisvus-pet-instance`, `lisvus-pcstat`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Pet.lean`; status `proven`; theorems `C4Spec.Proofs.Pet.deathLoss_zero_delta`, `C4Spec.Proofs.Pet.deathLoss_level1_636`, `C4Spec.Proofs.Pet.expAfterDeathLoss_zero_when_lost_ge`, `C4Spec.Proofs.Pet.expAfterDeathLoss_sub`, `C4Spec.Proofs.Pet.reviveRestored_zero_recovery`, `C4Spec.Proofs.Pet.reviveRestored_100`, `C4Spec.Proofs.Pet.reviveRestored_zero_lost`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/pet-death-loss.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/summon.rs::SummonState`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Pets/PetRules.js`, `src/GameServer/Pets/PetRuntime.js`, `src/GameServer/Actor/Generics/NpcDied.js`, `data/Pets/c4-stats.json`; symbols `TYPES`, `ownerShare`, `levelPenalty`, `deathLoss`, `levelFor`, `clamp`, `POLICY`, `award`, `recordDamage`, `rewardDamage`, `revive`, `die`
- Data audit: Vectors audit all levels 1..80 for npc 12077 (data delta from c4-stats) plus levels 1/2/20/40/79/80 for 12780 and 12564, loss > current EXP clamp, revive 0/50/100/33.3/-10/150 and C4 PvP/Siege zone exemptions; deathLoss/levelFor cross-checked against real PetRules and 12077 level-1 delta 636 -> 41. The 20-minute corpse window is a model constant and is not vector-pinned.
- Gap status: `open` - Native has no pet death/lostExp/revive path (G-05/G-08, issue #322); 2179 pet resurrection remains rejected by the hot skill runtime (resurrect.pet, issue #295). Pre-cutover JS applies pet death loss unconditionally while C4/Lisvus exempts PvP/Siege zones (R9); canonical vectors encode the C4 zone exemption and note the JS divergence.
- Issue: [#322](https://github.com/TON14/L2Solo/issues/322)
- Cross domains: D3, D2
- Plan: Implement pet death/revive with the C4 zone exemption in the hot pet/summon domain when it exists (#322); reuse C4Spec/Pet death-loss and revive models; wire 2179 pet resurrection (#295) with runtime tests for zone exemption, 20-minute expiry and rounding ties.

##### `pet.reward_pipeline` - Kill reward ordering with pet damage shares, owner shares and servitor penalty

- Rule mapping: registry rule `pet.reward_pipeline`
- Area: Pet and servitor reward shares
- In scope: yes
- Formula: gap = MobExperience.rewards(baseExp, baseSp, rewardLevel, npcLevel); overhit = resolveOverhit(context, gap.exp); petDamage = rewardDamage(overhit.adjustedExp, gap.sp); shares = sharesForLevels(participants, overhit.adjustedExp * remaining, gap.sp * remaining); owner: (exp*(1-share)*(1-servitorPenalty), sp*(1-share)) -> experienceReward; pet: (exp*share, sp*share) -> pet award
- Model: C4Spec/Pet.lean composition of owner-share split, damage-share remaining factor and party base factors with the existing Rewards/Party models; end-to-end pipeline vectors cross-check gap/overhit/shares against real MobExperience/OverhitReward/PartyRewardMath.
- C4 authority: Pre-cutover L2Solo JS PetRules/PetRuntime/NpcDied at commit b7df731ac > native l2-cold-world-core rewards/party queues (no hot pet/summon reward domain yet); C4/Lisvus L2PetInstance/PcStat owner-share and death rules are reference cross-checks
- Semantic owner: D1 owns pet/servitor reward formulas; missing hot pet/summon domain is D3 / issue #322; row owner: cov-d1d8
- Public citations: `l2solo-js-pet-rules`, `l2solo-js-pet-runtime`, `l2solo-js-pet-stats-data`, `l2solo-js-npc-died`, `lisvus-pet-instance`, `lisvus-pcstat`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Pet.lean`; status `proven`; theorems `C4Spec.Proofs.Pet.petOwnerAwardExpBase_zero`, `C4Spec.Proofs.Pet.petOwnerAwardExpBase_one`, `C4Spec.Proofs.Pet.ownerAwardExpBase_zero_share`, `C4Spec.Proofs.Pet.ownerAwardExpBase_full_share`, `C4Spec.Proofs.Pet.ownerAwardExpBase_no_penalty`, `C4Spec.Proofs.Pet.damageShareStep_used_le_one`, `C4Spec.Proofs.Pet.remainingShare_eq_of_le_one`, `C4Spec.Proofs.Pet.remainingShare_zero_of_ge_one`, `C4Spec.Proofs.Pet.partyBaseExp_zero_remaining`, `C4Spec.Proofs.Pet.partyBaseExp_one_remaining`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/pet-rewards.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/rewards.rs::kill_base_rewards`, `crates/l2-cold-world-core/src/rewards.rs::scale_kill_reward`; runtime: `crates/l2-server/src/game_server/party_rewards.rs::grant_party_kill_experience`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Actor/Generics/NpcDied.js`, `src/GameServer/Pets/PetRuntime.js`, `src/GameServer/Pets/PetRules.js`, `src/GameServer/Actor/Generics/ExperienceReward.js`; symbols `npcDied`, `rewardDamage`, `award`, `experienceReward`, `ownerShare`, `levelPenalty`
- Data audit: Vectors pin pipeline ordering for solo no-pet control, solo damage pet (100/1000 share -> pet 100, player 900), owner-share 0.1 baby (pet 100, owner 900), party2 owner-share split (1300 -> owner 1170 + pet 130), servitor penalty 0.3 (owner EXP 700, SP 100), overhit 250 + damage pet (adjusted 1250 -> pet 125, player 1125/90) and rate/expMul 3/2/0.22; gap/overhit/shares cross-checked against real modules.
- Gap status: `open` - Native player pipeline (kill/party/overhit/shares/rates/cap/karma) is wired, but pet damage shares, owner shares, servitor penalty and pet awards are absent from NpcDied-equivalent paths (G-05, issue #322); servitor_exp_penalty_pct has no runtime call site and SummonState lacks the summon skill id. Pet reward ordering is documented here as the reference pipeline for a future pet/servitor slice.
- Issue: [#322](https://github.com/TON14/L2Solo/issues/322)
- Cross domains: D3, D5
- Plan: Implement the pet/servitor stages as a pure pipeline function with the C4Spec model/vectors before wiring: record/reward pet damage, split owner share, apply servitor EXP penalty, award pet rates/caps, then feed remaining shares into the existing player pipeline; coordinate D3 hot pet/summon domain (#322, #293).

##### `event.seven_signs_festival_kill` - Seven Signs Festival run NPC kill override and offerings

- Rule mapping: registry rule `event.seven_signs_festival_kill`
- Area: Event, rate and preset scaling
- In scope: yes
- Formula: if !run || tag.counted || !session.actor: no tag/score change; else tag.counted = true; tag.respawn = now + tag.delay; eligible = round.admitted && tag.start == round.start && now < round.end && actor in round.members && distance <= 1300; if eligible: score += offerings (Primary 1, Secondary 2, Chest 5); else score unchanged; tagged NPCs never get normal rewards; no active run -> no mutation
- Model: Reference transcription of NpcRewards/Festival kill override via vectors: untagged normal rewards; tagged no normal rewards; early-return no-mutation cases (no run, already counted, no session actor); counted+respawn set before eligibility; ineligible tagged kills counted with no offerings/score; distance 1300 admitted vs 1301 rejected; offerings 1/2/5 and score increment; no Lean model.
- C4 authority: Pre-cutover L2Solo JS NpcRewards/Festival festivalRun override at commit b7df731ac; C4 Seven Signs festival is the public reference for the event structure
- Semantic owner: D1 owns festival kill reward override and festival death quartering semantics; Seven Signs runtime/scheduling is D6/events (#333); row owner: cov-d1d8
- Public citations: `l2solo-js-npc-rewards`, `l2solo-js-festival`, `l2solo-js-seven-signs`, `l2solo-js-death-experience`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/event-festival.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/seven_signs.rs::SevenSignsState`, `crates/l2-server/src/game_server/kill_rewards.rs::on_npc_killed`, `crates/l2-server/src/game_server/death.rs::on_player_died`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/World/Generics/NpcRewards.js`, `src/GameServer/Events/SevenSigns/Festival.js`, `src/GameServer/Events/SevenSigns/index.js`; symbols `npcRewards`, `festivalRun`, `kill`, `admit`, `room`
- Data audit: Vectors pin untagged normal rewards; tagged no normal rewards; early returns (no active run, already counted, no session actor) without tag mutation; ineligible tagged kills consuming the tag (counted=true, respawn=now+delay) with no offerings/score for round-not-admitted, start mismatch, now == end, non-member and distance 1301 (distance 1300 admitted); eligible kills with offerings Primary 1 / Secondary 2 / Chest 5, respawn=now+delay and score increment. CrossCheck asserts ineligible tagged kills consume the tag and eligible kills count.
- Gap status: `open` - Native Seven Signs runtime only implements cycle/status/dialog and records; festival rooms/waves, festivalRun NPC tags, the reward override and festival death quartering context are absent (issue 333; death context also 295). Normal NPC reward path does not special-case festival NPCs. Spoil Festival (skill 302) is a separate spoil feature and not this rule.
- Issue: [#333](https://github.com/TON14/L2Solo/issues/333)
- Cross domains: D6, D5
- Plan: When Seven Signs festival run/runtime is ported (#333), add the festivalRun tag and route Tagged NPC deaths to a Festival.kill handler that skips normal EXP/SP/drops and adds offerings; wire the festival death context so death.quarter_penalty applies; keep Spoil Festival separate and add runtime tests for eligibility/offerings.


### D2 - Economy / inventory / trade / items

Goal scope: Adena/items/stacks; inventory/weight/slot; drops/spoil/adena; shops/prices/tax; warehouse/fees; trade escrow/settlement/conservation; crafting/recipes; enchant/scroll/crystal rules; private stores/settlement; item data invariants.

#### Area inventory

| Area | Rows |
| --- | --- |
| Adena, items and stacks | `D2.adena-items-stacks`, `adena.wire_cap`, `stack.split_merge_cap` |
| Inventory capacity, weight and slots | `D2.inventory-weight-slots`, `inventory.capacity`, `inventory.slot_accounting`, `inventory.weight_limit_and_penalty`, `inventory.pickup_capacity` |
| Drops, spoil and Adena rounding | `D2.drops-spoil-adena`, `drop.deep_blue`, `drop.group_rate`, `drop.chance_roll`, `drop.item_selection`, `drop.amount_roll`, `spoil.chance_and_amount`, `item.drop_restrictions_and_pet_metadata`, `drop.ground_scatter_and_instances` |
| Shops, prices and tax | `D2.shops-prices-tax`, `shop.sell_price_and_guards`, `shop.castle_tax`, `shop.price_resolution`, `shop.buy_guards` |
| Warehouse and fees | `D2.warehouse-fees`, `warehouse.deposit_fee`, `warehouse.deposit_withdraw_conservation`, `warehouse.capacity`, `warehouse.item_eligibility` |
| Trade escrow, settlement and conservation | `D2.trade-escrow`, `trade.capacity_guards`, `trade.item_eligibility`, `trade.escrow_lifecycle`, `trade.settlement_conservation` |
| Crafting and recipes | `D2.crafting-recipes`, `craft.craft_level_and_learning`, `craft.material_and_limits`, `craft.manufacture_station` |
| Item data invariants | `D2.item-data-invariants`, `item.stackable_semantics`, `item.data_bounds`, `item.pet_locked_guards` |
| Enchant and crystal rules | `enchant.valid_target`, `enchant.chance_and_safe`, `enchant.outcome_and_break`, `enchant.crystal_yield` |
| Private stores and settlement | `store.limits_and_restrictions`, `store.settlement_conservation` |

#### Rows

| Row | Rule ID | Area | Classification | In scope | Lean | Refinement | Vectors | Gap | Owner | Issue |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `D2.adena-items-stacks` | - | Adena, items and stacks | open-gap | yes | not-modeled | none | 2 | partial | cov-d2 | [#338](https://github.com/TON14/L2Solo/issues/338) |
| `D2.inventory-weight-slots` | - | Inventory capacity, weight and slots | open-gap | yes | not-modeled | none | 2 | partial | cov-d2 | [#340](https://github.com/TON14/L2Solo/issues/340) |
| `D2.drops-spoil-adena` | - | Drops, spoil and Adena rounding | open-gap | yes | not-modeled | none | 4 | partial | cov-d2 | [#336](https://github.com/TON14/L2Solo/issues/336) |
| `D2.shops-prices-tax` | - | Shops, prices and tax | open-gap | yes | not-modeled | none | 3 | partial | cov-d2 | [#317](https://github.com/TON14/L2Solo/issues/317) |
| `D2.warehouse-fees` | - | Warehouse and fees | open-gap | yes | not-modeled | none | 3 | partial | cov-d2 | [#339](https://github.com/TON14/L2Solo/issues/339) |
| `D2.trade-escrow` | - | Trade escrow, settlement and conservation | open-gap | yes | not-modeled | none | 2 | partial | cov-d2 | [#291](https://github.com/TON14/L2Solo/issues/291) |
| `D2.crafting-recipes` | `craft.recipe_data` | Crafting and recipes | open-gap | yes | not-modeled | none | 1 | open | m3-data-audit | [#318](https://github.com/TON14/L2Solo/issues/318) |
| `D2.item-data-invariants` | `item.data_reference_integrity` | Item data invariants | open-gap | yes | not-modeled | none | 1 | open | m3-data-audit | [#318](https://github.com/TON14/L2Solo/issues/318) |
| `drop.deep_blue` | `drop.deep_blue` | Drops, spoil and Adena rounding | tested-only | yes | proven | none | 1 | partial | m3-d2 | [#336](https://github.com/TON14/L2Solo/issues/336) |
| `drop.group_rate` | `drop.group_rate` | Drops, spoil and Adena rounding | tested-only | yes | not-modeled | none | 1 | closed | m3-d2 | - |
| `drop.chance_roll` | `drop.chance_roll` | Drops, spoil and Adena rounding | tested-only | yes | not-modeled | none | 1 | closed | m3-d2 | - |
| `drop.item_selection` | `drop.item_selection` | Drops, spoil and Adena rounding | tested-only | yes | not-modeled | none | 1 | closed | m3-d2 | - |
| `drop.amount_roll` | `drop.amount_roll` | Drops, spoil and Adena rounding | tested-only | yes | not-modeled | none | 1 | closed | m3-d2 | - |
| `spoil.chance_and_amount` | `spoil.chance_and_amount` | Drops, spoil and Adena rounding | tested-only | yes | proven | none | 1 | partial | m3-d2 | [#338](https://github.com/TON14/L2Solo/issues/338) |
| `adena.wire_cap` | `adena.wire_cap` | Adena, items and stacks | proven | yes | proven | none | 1 | partial | m3-d2 | [#338](https://github.com/TON14/L2Solo/issues/338) |
| `stack.split_merge_cap` | `stack.split_merge_cap` | Adena, items and stacks | proven | yes | proven | none | 1 | closed | m3-d2 | - |
| `warehouse.deposit_fee` | `warehouse.deposit_fee` | Warehouse and fees | proven | yes | proven | none | 1 | partial | m3-d2 | [#340](https://github.com/TON14/L2Solo/issues/340) |
| `warehouse.deposit_withdraw_conservation` | `warehouse.deposit_withdraw_conservation` | Warehouse and fees | proven | yes | proven | none | 1 | partial | m3-d2 | [#340](https://github.com/TON14/L2Solo/issues/340) |
| `warehouse.capacity` | `warehouse.capacity` | Warehouse and fees | tested-only | yes | proven | none | 1 | partial | m3-warehouse | [#319](https://github.com/TON14/L2Solo/issues/319) |
| `inventory.capacity` | `inventory.capacity` | Inventory capacity, weight and slots | tested-only | yes | not-modeled | none | 1 | closed | m3-d2 | - |
| `trade.capacity_guards` | `trade.capacity_guards` | Trade escrow, settlement and conservation | tested-only | yes | proven | none | 1 | partial | m3-trade-capacity | [#320](https://github.com/TON14/L2Solo/issues/320) |
| `shop.sell_price_and_guards` | `shop.sell_price_and_guards` | Shops, prices and tax | proven | yes | proven | none | 1 | partial | m3-d2 | [#337](https://github.com/TON14/L2Solo/issues/337) |
| `shop.castle_tax` | `shop.castle_tax` | Shops, prices and tax | tested-only | yes | proven | none | 1 | partial | m3-shop-tax | [#317](https://github.com/TON14/L2Solo/issues/317) |
| `item.stackable_semantics` | `item.stackable_semantics` | Item data invariants | data-verified | yes | proven | none | 1 | partial | cov-d2 | [#318](https://github.com/TON14/L2Solo/issues/318) |
| `item.data_bounds` | `item.data_bounds` | Item data invariants | data-verified | yes | not-modeled | none | 1 | partial | cov-d2 | [#318](https://github.com/TON14/L2Solo/issues/318) |
| `item.drop_restrictions_and_pet_metadata` | `item.drop_restrictions_and_pet_metadata` | Drops, spoil and Adena rounding | tested-only | yes | proven | none | 1 | open | cov-d2 | [#337](https://github.com/TON14/L2Solo/issues/337) |
| `inventory.slot_accounting` | `inventory.slot_accounting` | Inventory capacity, weight and slots | tested-only | yes | proven | none | 1 | partial | cov-d2 | [#320](https://github.com/TON14/L2Solo/issues/320) |
| `inventory.weight_limit_and_penalty` | `inventory.weight_limit_and_penalty` | Inventory capacity, weight and slots | tested-only | yes | proven | none | 1 | open | cov-d2 | [#340](https://github.com/TON14/L2Solo/issues/340) |
| `inventory.pickup_capacity` | `inventory.pickup_capacity` | Inventory capacity, weight and slots | tested-only | yes | proven | none | 1 | open | cov-d2 | [#338](https://github.com/TON14/L2Solo/issues/338) |
| `drop.ground_scatter_and_instances` | `drop.ground_scatter_and_instances` | Drops, spoil and Adena rounding | tested-only | yes | not-modeled | none | 1 | closed | cov-d2 | - |
| `shop.price_resolution` | `shop.price_resolution` | Shops, prices and tax | tested-only | yes | proven | none | 1 | partial | cov-d2 | [#359](https://github.com/TON14/L2Solo/issues/359) |
| `shop.buy_guards` | `shop.buy_guards` | Shops, prices and tax | tested-only | yes | proven | none | 1 | partial | cov-d2 | [#317](https://github.com/TON14/L2Solo/issues/317) |
| `warehouse.item_eligibility` | `warehouse.item_eligibility` | Warehouse and fees | tested-only | yes | not-modeled | none | 1 | partial | cov-d2 | [#337](https://github.com/TON14/L2Solo/issues/337) |
| `trade.item_eligibility` | `trade.item_eligibility` | Trade escrow, settlement and conservation | tested-only | yes | not-modeled | none | 1 | partial | cov-d2 | [#337](https://github.com/TON14/L2Solo/issues/337) |
| `trade.escrow_lifecycle` | `trade.escrow_lifecycle` | Trade escrow, settlement and conservation | tested-only | yes | proven | none | 1 | partial | cov-d2 | [#360](https://github.com/TON14/L2Solo/issues/360) |
| `trade.settlement_conservation` | `trade.settlement_conservation` | Trade escrow, settlement and conservation | tested-only | yes | proven | none | 1 | partial | cov-d2 | [#360](https://github.com/TON14/L2Solo/issues/360) |
| `craft.craft_level_and_learning` | `craft.craft_level_and_learning` | Crafting and recipes | tested-only | yes | proven | none | 1 | partial | cov-d2 | [#318](https://github.com/TON14/L2Solo/issues/318) |
| `craft.material_and_limits` | `craft.material_and_limits` | Crafting and recipes | tested-only | yes | proven | none | 1 | partial | cov-d2 | [#337](https://github.com/TON14/L2Solo/issues/337) |
| `craft.manufacture_station` | `craft.manufacture_station` | Crafting and recipes | open-gap | yes | proven | none | 1 | open | cov-d2 | [#339](https://github.com/TON14/L2Solo/issues/339) |
| `enchant.valid_target` | `enchant.valid_target` | Enchant and crystal rules | tested-only | yes | proven | none | 1 | partial | cov-d2 | [#347](https://github.com/TON14/L2Solo/issues/347) |
| `enchant.chance_and_safe` | `enchant.chance_and_safe` | Enchant and crystal rules | tested-only | yes | proven | none | 1 | partial | cov-d2 | [#321](https://github.com/TON14/L2Solo/issues/321) |
| `enchant.outcome_and_break` | `enchant.outcome_and_break` | Enchant and crystal rules | proven | yes | proven | none | 1 | partial | cov-d2 | [#347](https://github.com/TON14/L2Solo/issues/347) |
| `enchant.crystal_yield` | `enchant.crystal_yield` | Enchant and crystal rules | tested-only | yes | proven | none | 1 | closed | cov-d2 | - |
| `store.limits_and_restrictions` | `store.limits_and_restrictions` | Private stores and settlement | tested-only | yes | proven | none | 1 | partial | cov-d2 | [#339](https://github.com/TON14/L2Solo/issues/339) |
| `store.settlement_conservation` | `store.settlement_conservation` | Private stores and settlement | tested-only | yes | proven | none | 1 | partial | cov-d2 | [#339](https://github.com/TON14/L2Solo/issues/339) |
| `item.pet_locked_guards` | `item.pet_locked_guards` | Item data invariants | tested-only | yes | proven | none | 1 | open | cov-d2 | [#337](https://github.com/TON14/L2Solo/issues/337) |

#### Row details

##### `D2.adena-items-stacks` - Adena, items and stack arithmetic (residual after D2 coverage)

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Adena, items and stacks
- In scope: yes
- Formula: Registered: adena.wire_cap, stack.split_merge_cap, item.stackable_semantics, item.data_bounds, item.drop_restrictions_and_pet_metadata, item.pet_locked_guards. Residual: aggregate multi-row Adena wallet cap (per-row enforcement only) and pickup stack-overflow precheck/restore (issue 338).
- Model: Proved integer core (transfer_adena_spec, split_stack_spec, merge_stacks_spec), C4Spec/Items models and vectors for item flags/guards/restricted sets. Residual aggregate-wallet, pickup conservation and canonical data-audit gaps remain.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-economy-verified / l2-items-core / l2-server persistence and inventory paths; row owner: cov-d2
- Public citations: `l2solo-js-economy-native`, `l2solo-rust-economy-verified`, `l2solo-js-database-player-warehouse`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/economy-adena-stack.json`, `oracle-vectors/item-rules.json`
- Rust implementation: Registered rules: crates/l2-economy-verified/src/lib.rs (transfer_adena, split_stack, merge_stacks) and l2-server persistence/shop/warehouse/ground runtime. Residual: l2-items-core stackable semantics and aggregate wallet checks.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/EconomyNative.js, src/DatabasePlayerWarehouse.js, src/GameServer/Actor/Backpack.js, src/GameServer/Item/Item.js, src/GameServer/Inventory/InventoryLimits.js
- Data audit: D2 coverage registers Adena/stack vectors, item flag/guard vectors and the item data-invariant baseline. Residual: aggregate multi-row wallet rows, pickup claim-before-award conservation (issue 338) and canonical item/shop numeric audit (D2-11).
- Gap status: `partial` - Adena/stack arithmetic and item guard models are registered; residual gaps are the aggregate multi-row Adena wallet cap, pickup conservation (issue 338), item metadata/guard wiring (issue 337) and canonical item/shop data reconciliation (D2-11, no confirmed mismatch).
- Issue: [#338](https://github.com/TON14/L2Solo/issues/338)
- Cross domains: D8, D3
- Plan: Decide and implement aggregate wallet cap or document per-row enforcement; fix pickup stack-overflow/restore conservation (issue 338); resolve item data gaps under issue 318 and run the canonical D2-11 audit; keep stack split/merge proofs unchanged.

##### `D2.inventory-weight-slots` - Inventory slot, weight and pickup invariants (residual after D2 coverage)

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Inventory capacity, weight and slots
- In scope: yes
- Formula: Registered: inventory.capacity, inventory.slot_accounting, inventory.weight_limit_and_penalty, inventory.pickup_capacity. Residual: runtime weight-grade wiring duplicate, f64 fractional parity, cold-bot load projection and legacy row conventions.
- Model: C4Spec/Warehouse (capacity/ExStorage), C4Spec/Inventory (slots, weight thresholds/effects, pickup refusal); vectors inventory-capacity.json and inventory-rules.json; proven C4Lean weight-penalty helpers. Residual wiring/duplicate helper and fractional parity remain.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server inventory/load paths, l2-c4-rules-verified (weight penalty) and l2-items-core; row owner: cov-d2
- Public citations: `l2solo-js-inventory-limits`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/inventory-capacity.json`, `oracle-vectors/inventory-rules.json`
- Rust implementation: Registered rules: crates/l2-server/src/game_server/packets.rs (inventory_limit) consumed by persistence/private_store/shop/ground runtime; crates/l2-items-core/src/trade_capacity.rs consumed by persistence.rs::settle_player_trade. Residual: l2-server stat_sources weight penalty and warehouse/craft slot conventions.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Inventory/InventoryLimits.js, src/GameServer/Inventory/PickupCapacity.js, src/GameServer/Items/C4WeightPenalty.js, src/GameServer/Actor/Backpack.js
- Data audit: inventory-capacity.json capacity matrix and inventory-rules.json slot/weight/pickup vectors (17 weight cases, 13 pickup cases cross-checked against PickupCapacity.refusal, slot accounting cases).
- Gap status: `partial` - Capacity, slots, weight thresholds/effects and pickup refusal are registered/modeled. Residual: runtime weight grade uses the duplicate l2-bot-party-core f64 helper instead of the proven integer core (issue 340); fractional parity and cold-bot load projection are tested-only; pickup claim-before-award conservation (issue 338) and slot convention edges (craft enchant filter, warehouse legacy rows) remain.
- Issue: [#340](https://github.com/TON14/L2Solo/issues/340)
- Cross domains: D3
- Plan: Replace/prove the duplicate runtime weight grade with equivalence tests (issue 340); add fractional/cold-bot load parity vectors; fix pickup conservation (issue 338); decide craft/warehouse row conventions.

##### `D2.drops-spoil-adena` - Drops, spoil and Adena rounding (residual after D2 coverage)

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Drops, spoil and Adena rounding
- In scope: yes
- Formula: Registered: drop.group_rate, drop.chance_roll, drop.item_selection, drop.amount_roll, drop.deep_blue, spoil.chance_and_amount, drop.ground_scatter_and_instances. Residual: Grand Boss Deep Blue context (issue 336), DoT attacker-level recording (issue 293), R-D2-1 geodata landing, RNG draw order and land_sweep full-bag conservation (issue 338).
- Model: C4Spec/Drops proves Deep Blue and spoil deterministic rules; drops-roll/deep-blue/spoil/drop-instances vectors cover the pipeline. Residual Grand Boss/DoT context, geodata landing and RNG draw-order parity are tested-only/recorded divergences.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-cold-world-core (rates) + l2-server kill_rewards/spoil_sweep runtime; row owner: cov-d2
- Public citations: `l2solo-js-progression-rates`, `l2solo-js-npc-rewards`, `l2solo-js-npc-received-hit`, `l2solo-js-spoil-sweep`, `lisvus-attackable`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/drops-deep-blue.json`, `oracle-vectors/drops-roll.json`, `oracle-vectors/spoil.json`, `oracle-vectors/drop-instances.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/rates.rs::group_rate`, `crates/l2-cold-world-core/src/rates.rs::deep_blue_rule`, `crates/l2-cold-world-core/src/rates.rs::deep_blue_highest_level`, `crates/l2-cold-world-core/src/rates.rs::reward_group_chance`, `crates/l2-cold-world-core/src/rates.rs::reward_group_roll`, `crates/l2-cold-world-core/src/rates.rs::select_drop_item`, `crates/l2-cold-world-core/src/rates.rs::roll_drop_amount`, `crates/l2-cold-world-core/src/rates.rs::spoil_item_plan`, `crates/l2-cold-world-core/src/rates.rs::roll_spoil_group`; runtime: `crates/l2-server/src/game_server/combat.rs::attacker_drop_levels`, `crates/l2-server/src/game_server/npc_world.rs::record_drop_attacker_levels`, `crates/l2-server/src/game_server/kill_rewards.rs::roll_reward_groups`, `crates/l2-server/src/game_server/kill_rewards.rs::on_npc_killed`, `crates/l2-server/src/game_server/spoil_sweep.rs::land_sweep`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Npc/Generics/ReceivedHit.js`, `src/GameServer/Npc/SpoilSweep.js`, `src/GameServer/ProgressionRates.js`, `src/GameServer/World/Generics/NpcRewards.js`; symbols `calculateRewards`, `calculateRewardItem`, `deepBlueRule`, `dropAmountBounds`, `dropAmountPlan`, `dropItemBaseChance`, `dropItemSelectionWeight`, `groupRate`, `npcRewards`, `receivedHit`, `rewardGroupRoll`, `rollDropAmount`, `rollSpoils`, `rollSpoilGroup`, `selectDropItem`, `spoilItemPlan`
- Data audit: drops-roll.json (53 vectors), drops-deep-blue.json (24), spoil.json (19), drop-instances.json (15 instances/scatter/reward-roll vectors); cross-checked against ProgressionRates.js for drop/spoil/Deep Blue; scatter geometry reference formula.
- Gap status: `partial` - Ordinary NPC Deep Blue, spoil rounding/amount, item selection/amount and ground instance/scatter rules are registered. Residual: Grand Boss NPCs 12001/12052/12169 use JS GrandBossRuntime.dropContext (issue 336); native DoT ticks do not record attacker levels (issue 293); R-D2-1 geodata landing and RNG draw order are recorded divergences; land_sweep full-bag/award-failure conservation (issue 338); party loot distribution modes remain issue 298.
- Issue: [#336](https://github.com/TON14/L2Solo/issues/336)
- Cross domains: D1, D3
- Plan: Implement Grand Boss Deep Blue context (issue 336) and DoT attacker recording (issue 293); decide geodata landing/draw order; define land_sweep full-bag/award-failure policy (issue 338); leave party loot distribution to issue 298.

##### `D2.shops-prices-tax` - Shops, prices and tax (residual after D2 coverage)

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Shops, prices and tax
- In scope: yes
- Formula: Registered: shop.price_resolution, shop.castle_tax, shop.sell_price_and_guards, shop.buy_guards. Residual: canonical item/shop data audit (D2-11), embedded buy-list provenance, admin/free shop path, setTax/treasury-spend UI and line-cap alignment.
- Model: C4Spec/Economy proves castle tax/treasury and shop price/buy cost/admission integers; C4Lean npc_buy_price_spec proves sale-price bounds; shop-sell/shop-tax/shop-rules vectors pin the matrix. SQL/observer wiring is tested-only.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-c4-rules-verified (npc_buy_price) + l2-siege-core tax + l2-server shop runtime; row owner: cov-d2
- Public citations: `l2solo-js-npc-sell-rules`, `l2solo-js-c4-beginner-shots`, `l2solo-js-c4-rules-native`, `l2solo-rust-c4-rules-verified`, `l2solo-js-castle-finance`, `l2solo-js-castle-services`, `l2solo-js-buy-shop`, `l2solo-js-purchase`, `l2solo-js-seven-signs`, `lisvus-castle`, `lisvus-request-buy-item`, `l2solo-js-seven-signs-rules`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/shop-sell.json`, `oracle-vectors/shop-tax.json`, `oracle-vectors/shop-rules.json`
- Rust implementation: pureCore: `crates/l2-c4-rules-verified/src/lib.rs::npc_buy_price`; runtime: `crates/l2-server/src/game_server/shop.rs::can_sell_item`, `crates/l2-server/src/game_server/shop.rs::sell_unit_price`, `crates/l2-server/src/game_server/shop.rs::build_sell_rows_and_map`, `crates/l2-server/src/game_server/shop.rs::on_sell`, `crates/l2-server/src/persistence.rs::sell_to_npc`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/C4RulesNative.js`, `src/GameServer/Items/C4BeginnerShots.js`, `src/GameServer/Items/NpcSellRules.js`; symbols `canSell`, `isRestricted`, `npcBuyPrice`, `npc_buy_price`, `rows`
- Data audit: shop-sell.json (24 vectors), shop-tax.json (50), shop-rules.json (35 price/admission vectors); buy-list closure and max base price audited in d2-baseline; canonical C4 merchant/shop audit still pending (D2-11).
- Gap status: `partial` - Castle tax/treasury (issue 317), sale price/guards, shop price resolution and buy guards are registered. Residual: no castle setTax/treasury-spend UI and castle ownership persistence (issue 317); admin/free shop audit and 250-vs-148 line cap (shop.buy_guards); embedded buy-list provenance and D2-11 canonical shop/item numeric audit; no NPC-sale tax (recorded policy).
- Issue: [#317](https://github.com/TON14/L2Solo/issues/317)
- Plan: Finish issue 317 residual UI/persistence; audit admin/free path and line caps; document embedded buy-list provenance and run the D2-11 canonical audit; keep NPC-sale tax policy documented as no-tax.

##### `D2.warehouse-fees` - Warehouse and fees (residual after D2 coverage)

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Warehouse and fees
- In scope: yes
- Formula: Registered: warehouse.capacity, warehouse.deposit_fee, warehouse.deposit_withdraw_conservation, warehouse.item_eligibility. Residual: clan/castle warehouse runtime, SQL reimplementation of proven deposit/withdraw, pet-locked/active-trade guards and canonical C4 fee citation.
- Model: l2-economy-lean proves fee/deposit/withdraw/round-trip conservation; C4Spec/Warehouse proves capacity/Expand Storage/ExStorage/admission; vectors warehouse.json, warehouse-capacity.json and warehouse-eligibility.json. SQL persistence and item eligibility are tested-only.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-economy-verified (warehouse pure core) + l2-server persistence/warehouse runtime; row owner: cov-d2
- Public citations: `l2solo-js-database-player-warehouse`, `l2solo-js-default-config`, `l2solo-js-economy-native`, `l2solo-js-personal-warehouse-limits`, `l2solo-js-response-index`, `l2solo-rust-economy-verified`, `lisvus-config`, `lisvus-pc-warehouse`, `lisvus-pc-warehouse-limit`, `lisvus-skills-xml-1300-1399`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/warehouse.json`, `oracle-vectors/warehouse-capacity.json`, `oracle-vectors/warehouse-eligibility.json`
- Rust implementation: pureCore: `crates/l2-economy-verified/src/lib.rs::warehouse_deposit_fee`, `crates/l2-economy-verified/src/lib.rs::warehouse_deposit`, `crates/l2-economy-verified/src/lib.rs::warehouse_withdraw`; runtime: `crates/l2-server/src/persistence.rs::compute_wh_deposit_fee`, `crates/l2-server/src/persistence.rs::warehouse_deposit_batch`, `crates/l2-server/src/persistence.rs::warehouse_withdraw_batch`, `crates/l2-server/src/game_server/warehouse.rs::on_warehouse_deposit`, `crates/l2-server/src/game_server/warehouse.rs::on_warehouse_withdraw`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/DatabasePlayerWarehouse.js`, `src/GameServer/EconomyNative.js`; symbols `WAREHOUSE_DEPOSIT_FEE_PER_SLOT`, `computeDepositFee`, `deductAdenaFee`, `transferPlayerWarehouseBatch`, `warehouseDeposit`, `warehouseDepositFee`, `warehouseWithdraw`
- Data audit: warehouse.json (25 fee/deposit/withdraw vectors), warehouse-capacity.json (48 capacity/ExStorage/admission), warehouse-eligibility.json (30 deposit/withdraw/blocked/NPC vectors cross-checked against WarehouseItemRules.canDeposit).
- Gap status: `partial` - Personal warehouse capacity/Expand Storage (issue 319), fee/conservation and deposit/withdraw eligibility are registered. Residual: proven warehouse_deposit/withdraw helpers are unused by l2-server (issue 340); pet-locked and active-trade admission guards (issue 337); no clan/castle warehouse runtime (issue 339); canonical C4 30-Adena fee citation still pending; SQL reimplementation and legacy slot counting tested-only.
- Issue: [#339](https://github.com/TON14/L2Solo/issues/339)
- Plan: Wire or prove SQL equivalence for warehouse deposit/withdraw (issue 340); add pet-locked/active-trade guards (issue 337); decide clan/castle warehouse scope (issue 339); pin the canonical C4 deposit-fee citation; keep capacity policy tests green.

##### `D2.trade-escrow` - Trade escrow, settlement and conservation (residual after D2 coverage)

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Trade escrow, settlement and conservation
- In scope: yes
- Formula: Registered: trade.item_eligibility, trade.escrow_lifecycle, trade.settlement_conservation, trade.capacity_guards. Residual: bot-vs-player policy deltas (D2-12), player-to-bot trade scope (issue 291), AFK bot market (issue 308) and SQL/f64 runtime-tested settlement.
- Model: C4Spec/Trade proves receiver capacity allowance, escrow confirmation state and settlement conservation (33 audited theorems total); trade-capacity.json and trade-settlement.json pin capacity, eligibility, escrow and conservation vectors. SQL transaction and f64 weight remain tested-only.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-trade-core / l2-server trade paths; row owner: cov-d2
- Public citations: `l2solo-js-bot-trade-service`, `l2solo-js-economy-native`, `l2solo-js-inventory-limits`, `l2solo-rust-economy-verified`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/trade-capacity.json`, `oracle-vectors/trade-settlement.json`
- Rust implementation: Registered: crates/l2-items-core/src/trade_capacity.rs and crates/l2-server/src/persistence.rs::settle_player_trade. Residual: trade escrow state machine and settlement conservation model.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Bot/BotTradeService.js (inventoryCapacity/prepareCommit), src/GameServer/PrivateStoreTrade.js, src/GameServer/Network/Request/AddTradeItem.js, src/GameServer/Network/Request/TradeDone.js, src/GameServer/Network/Request/TradeRequest.js
- Data audit: trade-capacity.json (30 receiver capacity vectors cross-checked against BotTradeService.inventoryCapacity), trade-settlement.json (14 eligibility + 6 offer + 17 escrow + 8 settlement/conservation vectors).
- Gap status: `partial` - Player trade offer eligibility, escrow lifecycle, settlement conservation and receiver capacity are registered. Residual: empty-trade allow/reject and bot retain/amount/line policy decision (D2-12, no confirmed bug); player-to-bot trade scope (issue 291); AFK bot market non-conservation is a separate path (issue 308); SQL transaction and f64 load stay tested-only.
- Issue: [#291](https://github.com/TON14/L2Solo/issues/291)
- Plan: Record/implement the D2-12 policy decision; add state-machine and randomized settlement tests; keep player-to-bot trade (issue 291) and AFK market (issue 308) separate; no player-trade conservation fix currently required.

##### `D2.crafting-recipes` - Recipe catalog CSV fields, parsing census and lookup data

- Rule mapping: registry rule `craft.recipe_data`
- Area: Crafting and recipes
- In scope: yes
- Formula: parse = split trimmed line on ";"; valid iff fields >= 11 and type non-empty; type = dwarven ? dwarven : common; numeric columns parsed as integers; item lists parsed from [id(amount)] tokens; lookups use the first row per recipeItemId/recipeId; baseline: rows 782, malformedRows 0, invalidTypes 0, badNumericFields 0, extraFieldRows 0, malformedItemLists 0, emptyMaterials 0, emptyNpcFees 0, nonPositiveMaterialAmounts 0, negativeNpcFeeAmounts 0, invalidLevels 0, negativeMpCosts 0, nonPositiveProductCounts 0, invalidSuccessRates 0, nonPositiveRecipeIds/RecipeItemIds/ProductIds 0; levels 1..9; mpCost 10..900; productCount 1..650; successRates {25:1,60:139,70:15,100:627}; uniqueRecipeIds 782; uniqueRecipeItemIds 781; duplicateRecipeItemIds [{recipeItemId:5008, recipeIds:[138,436], otherwiseIdentical:true, winnerRecipeId:138}]; audit passes iff the source file manifest and snapshot equal d2-baseline.json
- Model: No Lean model: recipe CSV parsing, data census and lookup collisions are pinned by the committed baseline and oracle vectors; parser and data are tested-only.
- C4 authority: C4 recipe CSV data model and pre-cutover L2Solo JS C4RecipeItems lookup semantics; canonical C4 recipe reconciliation remains open (D2-11).
- Semantic owner: l2-items-core recipe_items parser and l2-server data_loader/craft runtime; row owner: m3-data-audit
- Public citations: `l2solo-data-items-tree`, `l2solo-data-recipes-csv`, `l2solo-js-c4-recipe-items`, `l2solo-js-item-template-index`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/item-data-invariants.json`
- Rust implementation: pureCore: `crates/l2-items-core/src/recipe_items.rs::parse_recipes_csv`, `crates/l2-items-core/src/recipe_items.rs::parse_item_list`, `crates/l2-items-core/src/recipe_items.rs::parse_num`; runtime: `crates/l2-server/src/data_loader.rs::load_recipes`, `crates/l2-server/src/game_server/craft.rs::on_use_recipe_item`, `crates/l2-server/src/game_server/craft.rs::on_recipe_book_open`, `crates/l2-server/src/game_server/craft.rs::on_recipe_item_make_info`, `crates/l2-server/src/game_server/craft.rs::on_recipe_item_make_self`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Item/ItemTemplateIndex.js`, `src/GameServer/Items/C4RecipeItems.js`; symbols `RECIPE_DATA_PATH`, `find`, `findRequired`, `findStrict`, `indexFor`, `loadRecipeItems`, `nativeSource`, `resolve`, `resolveByProductId`, `resolveByRecipeId`
- Data audit: Read-only baseline in verification/c4/data-audit/d2-baseline.json and oracle vectors in oracle-vectors/item-data-invariants.json (recipe-census, recipe-lookup-collision and 6 recipe-parse-* example vectors). Snapshot: 782 rows (681 dwarven, 101 common), 0 malformed rows, 0 invalid types, 0 bad numeric fields, 0 extra-field rows, 0 malformed item lists, 0 empty materials, 0 empty NPC-fee lists, 0 non-positive material amounts, 0 negative NPC-fee amounts, 0 invalid levels, 0 negative MP costs, 0 non-positive product counts, 0 invalid success rates, 0 non-positive recipe/scroll/product ids; levels 1..9, mpCost 10..900, product counts 1..650, success rates 25:1, 60:139, 70:15, 100:627; 782 unique recipeIds and 781 unique recipeItemIds; duplicate recipeIds none; duplicate recipeItemIds [{recipeItemId:5008, recipeIds:[138,436], lines:[138,436], otherwiseIdentical:true, winnerRecipeId:138}]. Parse examples: recipe 1 mk_wooden_arrow product 17 x500, mpCost 30; recipe 143 mk_bone_arrow product 1341 x650, mpCost 80; recipe 680 common mk_fish_oil_average scroll 6920, product 6909, mpCost 75; recipe 138/436 mk_pata_i scroll 5008, product 264, mpCost 171, successRate 60; recipe 782 common mk_daisy_hairpin scroll 7700, product 7696, mpCost 138. Evidence: `verification/c4/data-audit/check_item_inventory_integrity.mjs`, `verification/c4/data-audit/d2-baseline.json`, `verification/c4/data-audit/README.md`
- Gap status: `open` - Open-gap baseline: recipe CSV shape census, first-match lookup collision (scroll 5008) and sample parsed rows are now pinned by the audit baseline and oracle vectors; no data files were modified and no recipe rows were invented. The 179 missing item references / 133 affected recipes remain the main gap and are tracked together with item.data_reference_integrity under issue 318. Craft level/learning, material/limit and manufacture-station rules are registered as craft.craft_level_and_learning, craft.material_and_limits and craft.manufacture_station (issue 339 feature gap); residual crafting areas stay in the D2 crafting row.
- Issue: [#318](https://github.com/TON14/L2Solo/issues/318)
- Plan: Remaining (issue 318): resolve the missing recipe item templates or prune/mark the 133 affected recipes; resolve the duplicate scroll 5008 collision; then add vectors/spec for craft level and learning, material plan and limits, and record the manufacture-station scope decision. Re-baseline with --emit-baseline and regenerate item-data-invariants.json after data changes.

##### `D2.item-data-invariants` - Item catalog, recipe, reward and shop reference integrity (baseline audit)

- Rule mapping: registry rule `item.data_reference_integrity`
- Area: Item data invariants
- In scope: yes
- Formula: fullCatalog = first-match(data/Items/{Armors,Weapons,Others}/*.json in loader order) union data/RaidBoss/c4_grand_bosses.json items[]; missingRefs = count(reference id not in fullCatalog); duplicateSelfIds = ids occurring more than once across data/Items catalogs; stackable census = explicit true / explicit false / missing over unique data/Items templates plus grand-boss overlay; price/mass bounds: finite number >= 0; reward bounds: overall finite >= 0, chance in [0,100], min/max non-negative integers with min <= max; audit passes iff the source file SHA-256 manifest and snapshot equal d2-baseline.json
- Model: No Lean model: read-only data inventory, reference-closure and bound checks pinned by the committed baseline and oracle vectors; canonical C4 numeric audit remains open.
- C4 authority: C4 item/recipe/reward/shop data semantics as represented by the pre-cutover L2Solo JS loaders and the audited repository data snapshot at commit 669313fbd366a414fcf8b9cff51e94639d66c9f0; canonical public C4 item-page reconciliation remains open (D2-11).
- Semantic owner: l2-server data_loader layer, l2-items-core recipe/shop data modules and the read-only data-audit harness; row owner: m3-data-audit
- Public citations: `l2solo-data-grand-bosses`, `l2solo-data-items-tree`, `l2solo-data-npcs-tree`, `l2solo-data-recipes-csv`, `l2solo-data-rewards-tree`, `l2solo-data-shop-buy-lists`, `l2solo-js-c4-late-town-gatekeepers`, `l2solo-js-c4-recipe-items`, `l2solo-js-datacache`, `l2solo-js-item`, `l2solo-js-item-template-index`, `l2solo-js-npc-shop-buy-lists`, `l2solo-rust-data-loader`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/item-data-invariants.json`
- Rust implementation: pureCore: `crates/l2-items-core/src/recipe_items.rs::parse_recipes_csv`, `crates/l2-items-core/src/npc_shop_buy_lists.rs::fetch_for_npc`, `crates/l2-items-core/src/npc_shop_buy_lists.rs::fetch_fallback`, `crates/l2-items-core/src/npc_shop_buy_lists.rs::all_entries`; runtime: `crates/l2-server/src/data_loader.rs::load_item_directory`, `crates/l2-server/src/data_loader.rs::insert_item_row`, `crates/l2-server/src/data_loader.rs::load_grand_boss_items`, `crates/l2-server/src/data_loader.rs::load_recipes`, `crates/l2-server/src/data_loader.rs::load_npc_rewards`, `crates/l2-server/src/game_server/craft.rs::on_use_recipe_item`, `crates/l2-server/src/game_server/shop.rs::on_purchase`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/DataCache.js`, `src/GameServer/Item/Item.js`, `src/GameServer/Item/ItemTemplateIndex.js`, `src/GameServer/Items/C4RecipeItems.js`, `src/GameServer/World/C4LateTownGatekeepers.js`, `src/GameServer/World/Generics/NpcShopBuyLists.js`; symbols `RECIPE_DATA_PATH`, `allEntries`, `fetchConsumable`, `fetchFallback`, `fetchForNpc`, `fetchStackable`, `find`, `findRequired`, `findStrict`, `indexFor`, `items`, `loadModel`, `loadRecipeItems`, `nativeSource`, `npcIds`, `npcRewards`, `npcs`, `resolve`, `resolveByProductId`, `resolveByRecipeId`, `rowForNpc`, `rowsForNpc`, `spawns`, `townNpc`
- Data audit: Read-only baseline in verification/c4/data-audit/d2-baseline.json, produced and checked by verification/c4/data-audit/check_item_inventory_integrity.mjs, with oracle vectors in oracle-vectors/item-data-invariants.json. Source manifest: 195 files (74 item catalogs, recipes.csv, 51 reward files, quest-NPC rewards, grand-boss overlay, embedded buy-list module, 65 top-level data/Npcs JSON files and crates/l2-server/src/data_loader.rs), SHA-256 pinned. Snapshot: item catalog 6,089 raw rows -> 6,084 unique ids plus 3 grand-boss items = 6,087; 5 duplicate ids (5550-5554, differing at template.class2); stackable flags 3,763 explicit true, 651 explicit false, 1,670 missing in data/Items (+3 grand-boss = 1,673 full catalog), 0 bad flag values; 0 bad prices, 0 bad masses, max price 48,800,000 (item 6365, data/Items/Weapons/c4_raid_bosses.json), max mass 10,980 (item 60, data/Items/Armors/armors.json). Recipes: 782 rows (681 dwarven, 101 common), 0 malformed rows, 0 invalid types, 0 bad numeric fields, 0 extra-field rows, 0 malformed item lists, 133 recipes reference 179 distinct missing ids in 634 references (101 scrolls, 108 materials, 58 products, 101 NPC-fee scrolls; the scroll and NPC-fee missing sets are identical); 0 invalid reference ids. Rewards: 51 files (all 50 zone manifests plus rewards.json), 3,368 rows, 8,178 groups (4,584 reward + 3,594 spoil), 19,764 item references, 0 missing, 0 bound or structure violations, 11 groups overall>100 (max 200 at NPC 12211); quest-NPC rewards 8 rows / 18 groups / 35 references / 0 missing; epic drops 3 rows / 0 missing. Shops: 87 lists, 100 NPC shops, 8 fallback keys, 3,832 entries, 544 unique item ids, 0 missing templates, 3,799 explicit base prices + 33 fallback prices, 0 bad base prices, max base price 12,000,000 (list 73, item 5175), 0 bad list indices, unreferenced list [71], 0 missing NPC references (98 resolve in data/Npcs, 2 inline late-town merchants 8256/8300 in the loader table; all 65 top-level data/Npcs files and the loader source are hashed in sourceFiles). Evidence: `verification/c4/data-audit/check_item_inventory_integrity.mjs`, `verification/c4/data-audit/d2-baseline.json`, `verification/c4/data-audit/README.md`
- Gap status: `open` - Open-gap baseline: the read-only harness now encodes the D2 discovery counts and fails on any drift; data files were not modified and no missing items were invented. Known gaps pinned in the baseline: 133 recipes / 179 missing ids, 5 duplicate item ids, 1,670 + 3 missing explicit stackable flags, 1 duplicate recipe-scroll mapping (recipeItemId 5008 maps recipes 138 and 436; recipe 436 is shadowed), unreferenced shop list 71 and untracked buy-list provenance. Next steps: resolve duplicate ids and stackable flags, import the missing item templates or prune/mark the affected recipes (issue 318), then run the canonical C4 item/shop price/weight/stackable audit (D2-11, issue 359); item stackable flag semantics and numeric bounds are separately registered as item.stackable_semantics and item.data_bounds and re-baseline before regenerating vectors.
- Issue: [#318](https://github.com/TON14/L2Solo/issues/318)
- Cross domains: D3, D8
- Plan: Remaining (issue 318): resolve duplicate selfIds 5550-5554 and decide the effective template.class2; add explicit etc.stackable flags (the strict vs permissive defaults are documented in item.stackable_semantics) for the 1,670 data/Items templates and 3 grand-boss items; import the 179 missing recipe items or prune/flag the 133 affected recipes; remove or justify unreferenced buy list 71 and track the buy-list data generator provenance; then run the canonical C4 item/shop price/weight/stackable audit (D2-11, issue 359), refresh d2-baseline.json with --emit-baseline and regenerate item-data-invariants.json. extend the rule and audit to other relation catalogs (starter items, exchange/SA catalogs, PK/player-drop eligibility lists) when those are reconciled; D2-6 pet-metadata guards are tracked in issue 337.

##### `drop.deep_blue` - Deep Blue level-gap penalty, chance multiplier and minimum chance

- Rule mapping: registry rule `drop.deep_blue`
- Area: Drops, spoil and Adena rounding
- In scope: yes
- Formula: highestLevel = max(killerLevel, ...attackerLevels) over positive finite levels; levelGap = npcLevel > 0 ? highestLevel - npcLevel : 0; active = levelGap >= 9; penaltyPercent = active ? (levelGap - 8) * 9 : 0; chanceMultiplier = active ? max(0, (100 - penaltyPercent) / 100) / 3 : 1; minimumChance = active ? 0.0001 : 0; active Adena rate = rate * chanceMultiplier / dropRate (0 when dropRate <= 0), non-Adena rate = rate * chanceMultiplier
- Model: C4Spec.Drops deepBlueRule/deepBlueChanceMultiplier/deepBlueRate/groupChance exact rational model; runtime f64 penalty and RNG hit draw stay tested-only.
- C4 authority: C4 L2DropData MAX_CHANCE = 1,000,000 (0.0001% floor) and the 9-level-gap Deep Blue rule; L2J Lisvus L2Attackable reward/spoil reference > pre-cutover L2Solo JS parity reference
- Semantic owner: l2-cold-world-core (rates) + l2-server combat/kill_rewards/spoil_sweep runtime; row owner: m3-d2
- Public citations: `l2solo-js-effect-ticker`, `l2solo-js-grand-boss-rules`, `l2solo-js-grand-boss-runtime`, `l2solo-js-npc-received-hit`, `l2solo-js-npc-rewards`, `l2solo-js-progression-rates`, `l2solo-js-spoil-sweep`, `lisvus-attackable`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Drops.lean`; status `proven`; theorems `C4Spec.Proofs.Drops.deepBlueRule_gap8_inactive`, `C4Spec.Proofs.Drops.deepBlueRule_gap9`, `C4Spec.Proofs.Drops.deepBlueRule_gap10`, `C4Spec.Proofs.Drops.deepBlueRule_gap20_zero_multiplier`, `C4Spec.Proofs.Drops.deepBlueRule_multi_attacker_eq`, `C4Spec.Proofs.Drops.highestAttackerLevel_mem_le`, `C4Spec.Proofs.Drops.highestAttackerLevel_eq_of_mem_all_le`, `C4Spec.Proofs.Drops.deepBlueActiveOn_iff`, `C4Spec.Proofs.Drops.deepBluePenaltyPercent_mono`, `C4Spec.Proofs.Drops.deepBlueChanceMultiplier_antitone`, `C4Spec.Proofs.Drops.deepBlueChanceMultiplier_nonneg`, `C4Spec.Proofs.Drops.deepBlueChanceMultiplier_le_one_third`, `C4Spec.Proofs.Drops.deepBlueRate_inactive`, `C4Spec.Proofs.Drops.deepBlueRate_adena_x1`, `C4Spec.Proofs.Drops.deepBlueRate_adena_preset_cancels`, `C4Spec.Proofs.Drops.deepBlueRate_adena_zero_drop_rate`, `C4Spec.Proofs.Drops.groupChance_ge_minimum`, `C4Spec.Proofs.Drops.groupChance_le_100`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/drops-deep-blue.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/rates.rs::deep_blue_rule`, `crates/l2-cold-world-core/src/rates.rs::deep_blue_highest_level`, `crates/l2-cold-world-core/src/rates.rs::deep_blue_rule_for_levels`, `crates/l2-cold-world-core/src/rates.rs::reward_group_chance`, `crates/l2-cold-world-core/src/rates.rs::reward_group_roll`; runtime: `crates/l2-server/src/game_server/combat.rs::attacker_drop_levels`, `crates/l2-server/src/game_server/npc_world.rs::record_drop_attacker_levels`, `crates/l2-server/src/game_server/kill_rewards.rs::roll_reward_groups`, `crates/l2-server/src/game_server/kill_rewards.rs::on_npc_killed`, `crates/l2-server/src/game_server/spoil_sweep.rs::land_sweep`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Effects/EffectTicker.js`, `src/GameServer/Npc/Generics/ReceivedHit.js`, `src/GameServer/Npc/SpoilSweep.js`, `src/GameServer/ProgressionRates.js`, `src/GameServer/RaidBoss/GrandBossRules.js`, `src/GameServer/RaidBoss/GrandBossRuntime.js`, `src/GameServer/World/Generics/NpcRewards.js`; symbols `DEEP_BLUE_CHANCE_DIVISOR`, `DEEP_BLUE_LEVEL_GAP`, `DEEP_BLUE_PENALTY_PER_LEVEL`, `DROP_REWARD_RANGE`, `MIN_DEEP_BLUE_CHANCE`, `PRESETS`, `actingPlayer`, `amountMultiplier`, `applyDamage`, `applyDot`, `attackerLevel`, `awardDrop`, `buildProfile`, `data`, `deepBlueLevelGap`, `deepBlueRule`, `dropAmountPlan`, `dropContext`, `dropItemBaseChance`, `dropItemSelectionChance`, `dropItemSelectionWeight`, `fetchSpoilGroups`, `groupRate`, `hasSpoils`, `isGrandBoss`, `normalizePreset`, `npcRewards`, `numberOr`, `questAdena`, `receivedHit`, `recordDamage`, `rewardGroupRoll`, `rollDropAmount`, `rollGroup`, `rollSpoilGroup`, `rollSpoils`, `spawnGroundDrop`, `spoilItemPlan`, `templateId`
- Data audit: Deep Blue gap matrix (8/9/10/18/19/20+), penalty and multiplier values, negative/missing/zero levels, ordinary-NPC multi-attacker selection, Adena normalization at x1/x10/rate2/drop0 and minimum-chance boundaries in drops-deep-blue.json, cross-checked against real ProgressionRates.js. Grand Boss dropContext (ids 12001/12052/12169, main contributor + <= npcLevel+8 filter) and DoT-tick attacker recording are not vector-covered and remain open gaps (issues 336 and 293).
- Gap status: `partial` - D2-2 fixed for ordinary NPCs: normal drops consume recorded highest/last attacker levels like JS; spoil path already used highest/last and remains unchanged (positive control). C4Spec proves the deterministic rational rule; f64/RNG stay tested-only. Vectors cover gap 8/9/10/18/19/20+, negative/missing levels, ordinary multi-attacker maximum, Adena normalization at x1/x10/rate2/drop0 and the minimum-chance floor. Remaining open gaps: Grand Boss NPCs 12001/12052/12169 use JS GrandBossRuntime.dropContext (main in-range damage contributor as killerLevel and attackerLevels filtered to <= npcLevel + 8) which native does not implement (issue 336); native DoT ticks do not record attacker levels like JS EffectTicker (issue 293); native cold path keeps the single-killer JS-cold contract.
- Issue: [#336](https://github.com/TON14/L2Solo/issues/336)
- Cross domains: D1, D3

##### `drop.group_rate` - Drop and spoil group rate classification (epic/Adena/spoil precedence)

- Rule mapping: registry rule `drop.group_rate`
- Area: Drops, spoil and Adena rounding
- In scope: yes
- Formula: rate = (kind == drop && group.epic) ? epicDrop : (group contains item 57) ? adena : (kind == spoil ? spoil : drop)
- Model: No Lean model: rate-profile composition and finite f64 selection are pinned by vectors (D1 owns profile construction; D2 owns group classification).
- C4 authority: C4/L2J Lisvus Rates.properties defaults (RateDropItems/RateDropAdena/RateDropSpoil) and C4 epic one-item drop semantics; L2Solo pre-cutover JS groupRate as parity reference
- Semantic owner: l2-cold-world-core (rates) + l2-server reward profile construction; row owner: m3-d2
- Public citations: `l2solo-js-progression-rates`, `lisvus-rates-properties`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/drops-roll.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/rates.rs::group_rate`; runtime: `crates/l2-server/src/game_server/kill_rewards.rs::reward_rate_profile`, `crates/l2-server/src/game_server/kill_rewards.rs::on_npc_killed`, `crates/l2-server/src/game_server/spoil_sweep.rs::land_sweep`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/ProgressionRates.js`; symbols `DEEP_BLUE_CHANCE_DIVISOR`, `DEEP_BLUE_LEVEL_GAP`, `DEEP_BLUE_PENALTY_PER_LEVEL`, `MIN_DEEP_BLUE_CHANCE`, `PRESETS`, `amountMultiplier`, `attackerLevel`, `buildProfile`, `deepBlueLevelGap`, `deepBlueRule`, `dropAmountPlan`, `dropItemBaseChance`, `dropItemSelectionChance`, `dropItemSelectionWeight`, `groupRate`, `normalizePreset`, `numberOr`, `questAdena`, `rewardGroupRoll`, `rollDropAmount`, `rollGroup`, `rollSpoilGroup`, `spoilItemPlan`
- Data audit: drops-roll.json group-rate matrix: normal/Adena/epic/spoil precedence, epic+Adana combinations, spoil-rate and drop-rate fallbacks, explicit custom rates, zero rates and invalid-value fallbacks; cross-checked against real ProgressionRates.groupRate.
- Gap status: `closed` - Group classification matches JS for finite profiles, including epic-before-Adena precedence for drops and epic ignored for spoils; data_loader apply_epic_drops appends epic groups with epic=true. D1 owns rate-profile/preset construction; vectors cover the D2 classification matrix.
- Issue: none
- Cross domains: D1

##### `drop.chance_roll` - Drop group landing chance clamp and RNG hit predicate

- Rule mapping: registry rule `drop.chance_roll`
- Area: Drops, spoil and Adena rounding
- In scope: yes
- Formula: scaled = max(0, overall) * nonNegOr(rate, 1); chance = min(100, max(minimumChance, scaled)); hit = chance > 0 && rng()*100 <= chance; rate = Deep Blue-adjusted group rate; minimumChance = active ? 0.0001 : 0
- Model: No Lean model for the f64 chance/RNG path; deterministic Deep Blue rate/floor components are proved in C4Spec/Drops.lean; chance clamp and RNG tie are pinned by vectors.
- C4 authority: pre-cutover L2Solo JS rollGroup/rewardGroupRoll as parity reference; L2J Lisvus L2Attackable drop chance as public C4 reference emulator; C4 percentage chance semantics
- Semantic owner: l2-cold-world-core (rates) + l2-server kill_rewards; row owner: m3-d2
- Public citations: `l2solo-js-npc-rewards`, `l2solo-js-progression-rates`, `lisvus-attackable`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/drops-roll.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/rates.rs::reward_group_chance`, `crates/l2-cold-world-core/src/rates.rs::reward_group_roll`, `crates/l2-cold-world-core/src/rates.rs::amount_multiplier`; runtime: `crates/l2-server/src/game_server/kill_rewards.rs::roll_reward_groups`, `crates/l2-server/src/game_server/kill_rewards.rs::on_npc_killed`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/ProgressionRates.js`, `src/GameServer/World/Generics/NpcRewards.js`; symbols `DEEP_BLUE_CHANCE_DIVISOR`, `DEEP_BLUE_LEVEL_GAP`, `DEEP_BLUE_PENALTY_PER_LEVEL`, `MIN_DEEP_BLUE_CHANCE`, `PRESETS`, `amountMultiplier`, `attackerLevel`, `awardDrop`, `buildProfile`, `deepBlueLevelGap`, `deepBlueRule`, `dropAmountPlan`, `dropItemBaseChance`, `dropItemSelectionChance`, `dropItemSelectionWeight`, `groupRate`, `normalizePreset`, `npcRewards`, `numberOr`, `questAdena`, `rewardGroupRoll`, `rollDropAmount`, `rollGroup`, `rollSpoilGroup`, `spawnGroundDrop`, `spoilItemPlan`
- Data audit: drops-roll.json chance vectors: overall 0/1/50/100/150/200 and x1/x10 profiles, 100 clamp, tie and just-above misses, Deep Blue gaps 8/10 and multi-attacker input, and the 0.0001% minimum-chance floor; cross-checked against ProgressionRates.rewardGroupRoll.
- Gap status: `closed` - Native formula matches JS for finite inputs, including the <= tie, 100 clamp, and the Deep Blue minimum chance allowing an overall-0 group to land. Vectors pin chance/hit/amountMultiplier/itemRate at boundaries; f64/RNG remain tested-only.
- Issue: none
- Cross domains: D1

##### `drop.item_selection` - Per-group weighted item selection

- Rule mapping: registry rule `drop.item_selection`
- Area: Drops, spoil and Adena rounding
- In scope: yes
- Formula: baseChance = max(0, overall) * max(0, item.chance) / 100; weight = min(100, baseChance * nonNegOr(itemRate, 1)); keep weight > 0; total = sum(weights); if total <= 0 -> none (no RNG draw); roll = rng() * total; pick first item with cumulative partition > roll else last positive-weight item
- Model: No Lean model: weighted f64 partition selection and RNG draw are pinned by vectors; deterministic weight formula is documented.
- C4 authority: pre-cutover L2Solo JS selectDropItem/dropItemSelectionWeight as parity reference; L2J Lisvus one-reward-item-per-group semantics; C4 drop group behavior
- Semantic owner: l2-cold-world-core (rates) + l2-server kill_rewards; row owner: m3-d2
- Public citations: `l2solo-js-npc-rewards`, `l2solo-js-progression-rates`, `lisvus-attackable`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/drops-roll.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/rates.rs::drop_item_base_chance`, `crates/l2-cold-world-core/src/rates.rs::drop_item_selection_weight`, `crates/l2-cold-world-core/src/rates.rs::select_drop_item`; runtime: `crates/l2-server/src/game_server/kill_rewards.rs::roll_reward_groups`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/ProgressionRates.js`, `src/GameServer/World/Generics/NpcRewards.js`; symbols `DEEP_BLUE_CHANCE_DIVISOR`, `DEEP_BLUE_LEVEL_GAP`, `DEEP_BLUE_PENALTY_PER_LEVEL`, `MIN_DEEP_BLUE_CHANCE`, `PRESETS`, `amountMultiplier`, `attackerLevel`, `awardDrop`, `buildProfile`, `deepBlueLevelGap`, `deepBlueRule`, `dropAmountPlan`, `dropItemBaseChance`, `dropItemSelectionChance`, `dropItemSelectionWeight`, `groupRate`, `normalizePreset`, `npcRewards`, `numberOr`, `questAdena`, `rewardGroupRoll`, `rollDropAmount`, `rollGroup`, `rollSpoilGroup`, `spawnGroundDrop`, `spoilItemPlan`
- Data audit: drops-roll.json selection vectors: equal/unequal weights, tie boundary, 100 cap, zero-weight filter, all-zero total (no RNG draw), duplicate item ids, fractional weights and base-chance caps; cross-checked against ProgressionRates.selectDropItem.
- Gap status: `closed` - Native matches JS draw order and last-positive fallback; 100 weight cap, zero filter, duplicate rows, all-zero null (no RNG draw) and fractional/tie boundaries are pinned by vectors. Selection always uses the base item rate, so Deep Blue does not shrink item weights.
- Issue: none
- Cross domains: D1

##### `drop.amount_roll` - Drop item amount plan and RNG repeats

- Rule mapping: registry rule `drop.amount_roll`
- Area: Drops, spoil and Adena rounding
- In scope: yes
- Formula: scaledChance = max(100, baseChance * nonNegOr(rate, 1)); guaranteed = floor(scaledChance / 100); remainder = scaledChance - guaranteed * 100; repeats = guaranteed + (rng()*100 < remainder ? 1 : 0); per repeat add (min == max ? min : floor(rng()*(max-min+1)) + min); amount = max(1, sum)
- Model: No Lean model: f64 scaled chance, RNG draws and integer repeat loop are pinned by vectors with explicit RNG draw counts.
- C4 authority: pre-cutover L2Solo JS dropAmountPlan/rollDropAmount as parity reference; L2J Lisvus reward amount rate; C4 drop amount semantics
- Semantic owner: l2-cold-world-core (rates) + l2-server kill_rewards; row owner: m3-d2
- Public citations: `l2solo-js-npc-rewards`, `l2solo-js-progression-rates`, `lisvus-attackable`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/drops-roll.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/rates.rs::roll_drop_amount`, `crates/l2-cold-world-core/src/rates.rs::expected_drop_amount`; runtime: `crates/l2-server/src/game_server/kill_rewards.rs::roll_reward_groups`, `crates/l2-cold-world-core/src/rewards.rs::roll_rewards_for_fight`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/ProgressionRates.js`, `src/GameServer/World/Generics/NpcRewards.js`; symbols `DEEP_BLUE_CHANCE_DIVISOR`, `DEEP_BLUE_LEVEL_GAP`, `DEEP_BLUE_PENALTY_PER_LEVEL`, `MIN_DEEP_BLUE_CHANCE`, `PRESETS`, `amountMultiplier`, `attackerLevel`, `awardDrop`, `buildProfile`, `deepBlueLevelGap`, `deepBlueRule`, `dropAmountPlan`, `dropItemBaseChance`, `dropItemSelectionChance`, `dropItemSelectionWeight`, `groupRate`, `normalizePreset`, `npcRewards`, `numberOr`, `questAdena`, `rewardGroupRoll`, `rollDropAmount`, `rollGroup`, `rollSpoilGroup`, `spawnGroundDrop`, `spoilItemPlan`
- Data audit: drops-roll.json amount vectors: guaranteed repeats (itemRate 2, x50), remainder hit/miss, min==max draw skip, range endpoints, fractional min/max floors, min=max=0 -> 1, overall 0/100/150/200 and RNG draw counts; cross-checked against ProgressionRates.rollDropAmount.
- Gap status: `closed` - Vectors cover guaranteed repeats (itemRate 2, x50), remainder hit/miss, min==max draw skipping, fractional min/max floors, min=max=0 -> 1 and RNG draw counts; native matches JS rollDropAmount. overall > 100 is treated as valid yield semantics.
- Issue: none
- Cross domains: D1

##### `spoil.chance_and_amount` - Independent spoil rows with 4-decimal rounding, guaranteed rolls and remainder

- Rule mapping: registry rule `spoil.chance_and_amount`
- Area: Drops, spoil and Adena rounding
- In scope: yes
- Formula: baseChance = overall*item.chance/100; rate = spoil group rate * (Deep Blue ? chanceMultiplier : 1), Adena row 57 also / dropRate (or 0); scaled = baseRate>0 && baseChance>0 ? max(0.0001, round(baseChance*rate*10000)/10000) : 0; guaranteed = floor(scaled/100); remainder = scaled - guaranteed*100; min = max(1, floor(item.min||1)); max = max(min, floor(item.max||min)); amount = guaranteed>0 ? draw(min*guaranteed, max*guaranteed) : 0; if rng()*100 < remainder add draw(min,max); include iff amount>0
- Model: C4Spec.Drops spoilChanceUnits/spoilScaledChance/spoilGuaranteed/spoilRemainderUnits/spoilYieldMin/spoilYieldMax exact integer/rational model with 4-decimal round-half-up and 0.0001% floor; RNG draws stay tested-only.
- C4 authority: pre-cutover L2Solo JS spoilItemPlan/rollSpoilGroup as parity reference (Deep Blue killer/attacker context from ReceivedHit/SpoilSweep); L2J Lisvus L2Attackable per-row spoil reward and 1,000,000 chance floor > C4 spoil semantics
- Semantic owner: l2-cold-world-core (rates) + l2-server spoil_sweep; row owner: m3-d2
- Public citations: `l2solo-js-npc-received-hit`, `l2solo-js-progression-rates`, `l2solo-js-spoil-sweep`, `lisvus-attackable`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Drops.lean`; status `proven`; theorems `C4Spec.Proofs.Drops.spoilGuaranteed_add_remainder`, `C4Spec.Proofs.Drops.spoilRemainderUnits_lt`, `C4Spec.Proofs.Drops.spoilGuaranteed_eq_zero_iff`, `C4Spec.Proofs.Drops.spoilGuaranteed_pos_iff`, `C4Spec.Proofs.Drops.spoilRemainderPercent_nonneg`, `C4Spec.Proofs.Drops.spoilRemainderPercent_lt_100`, `C4Spec.Proofs.Drops.spoilChanceUnits_ge_one_of_positive`, `C4Spec.Proofs.Drops.spoilChanceUnits_eq_zero_of_nonpositive`, `C4Spec.Proofs.Drops.spoilScaledChance_nonneg`, `C4Spec.Proofs.Drops.spoilScaledChance_pos_of_positive`, `C4Spec.Proofs.Drops.spoilChanceUnits_floor_below_001`, `C4Spec.Proofs.Drops.spoilChanceUnits_tie_rounds_up`, `C4Spec.Proofs.Drops.spoilChanceUnits_second_tie_rounds_up`, `C4Spec.Proofs.Drops.spoilChanceUnits_below_tie_rounds_down`, `C4Spec.Proofs.Drops.spoilGuaranteed_known_values`, `C4Spec.Proofs.Drops.spoilRemainderUnits_known_values`, `C4Spec.Proofs.Drops.spoilScaledChance_lt_100_iff`, `C4Spec.Proofs.Drops.spoilGuaranteed_zero_iff_scaled_lt_100`, `C4Spec.Proofs.Drops.spoilMinAmount_pos`, `C4Spec.Proofs.Drops.spoilMaxAmount_ge_min`, `C4Spec.Proofs.Drops.spoilYieldMin_eq_zero_of_no_guarantee`, `C4Spec.Proofs.Drops.spoilYieldMax_eq_zero_of_zero_units`, `C4Spec.Proofs.Drops.spoilYieldMin_le_max`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/spoil.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/rates.rs::spoil_item_plan`, `crates/l2-cold-world-core/src/rates.rs::roll_spoil_group`, `crates/l2-cold-world-core/src/rng.rs::js_round`; runtime: `crates/l2-server/src/game_server/spoil_sweep.rs::land_sweep`, `crates/l2-cold-world-core/src/rewards.rs::roll_spoil_for_fight`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Npc/Generics/ReceivedHit.js`, `src/GameServer/Npc/SpoilSweep.js`, `src/GameServer/ProgressionRates.js`; symbols `DEEP_BLUE_CHANCE_DIVISOR`, `DEEP_BLUE_LEVEL_GAP`, `DEEP_BLUE_PENALTY_PER_LEVEL`, `MIN_DEEP_BLUE_CHANCE`, `PRESETS`, `amountMultiplier`, `attackerLevel`, `buildProfile`, `deepBlueLevelGap`, `deepBlueRule`, `dropAmountPlan`, `dropItemBaseChance`, `dropItemSelectionChance`, `dropItemSelectionWeight`, `fetchSpoilGroups`, `groupRate`, `hasSpoils`, `normalizePreset`, `numberOr`, `questAdena`, `receivedHit`, `rewardGroupRoll`, `rollDropAmount`, `rollGroup`, `rollSpoilGroup`, `rollSpoils`, `spoilItemPlan`
- Data audit: spoil.json plan and roll vectors: 4-decimal rounding ties (312.5->313, 937.5->938, 156.25->156), 0.0001% floor, guaranteed/remainder splits (100.5, 150, 200, x50), min/max clamps, Adena normalization at x10, Deep Blue gap 8/10 and multi-attacker context, independent multi-row landing, and RNG draw counts; cross-checked against real ProgressionRates.spoilItemPlan/rollSpoilGroup.
- Gap status: `partial` - Rounding tie/floor, guaranteed/remainder, min/max clamps, Adena normalization and Deep Blue attacker context are pinned by spoil.json (cross-checked against real JS); C4Spec proves the deterministic rational split while RNG/f64 stay tested-only. Remaining gap: land_sweep full-bag and award-failure conservation policy (D2-8 family, issue 338) and full-bag/spoil retention semantics versus pre-cutover JS bot reserved awards.
- Issue: [#338](https://github.com/TON14/L2Solo/issues/338)
- Cross domains: D1, D3

##### `adena.wire_cap` - Adena wire cap (2,147,483,647) and transfer conservation

- Rule mapping: registry rule `adena.wire_cap`
- Area: Adena, items and stacks
- In scope: yes
- Formula: MAX_ADENA = MAX_STACK = 2147483647; transfer_adena(from, to, amount) = valid iff amount > 0, from <= MAX_ADENA, to <= MAX_ADENA, amount <= from, amount <= MAX_ADENA - to; result {fromAdena: from - amount, toAdena: to + amount} with from + to conserved and both <= MAX_ADENA
- Model: l2-economy-verified transfer_adena + EconomyLean.Proofs.transfer_adena_spec exact conservation and both-balance <= MAX_ADENA; aggregate multi-row wallet cap, SQL transactions and pickup overflow are tested-only.
- C4 authority: C4 signed-32 wire Adena cap (2,147,483,647) and L2Solo pre-cutover JS MAX_ADENA conventions; pure-core conservation proved via Aeneas-extracted transfer_adena_spec
- Semantic owner: l2-economy-verified (Adena/stack pure core) + l2-server persistence/shop/warehouse/ground_items runtime; row owner: m3-d2
- Public citations: `l2solo-js-economy-native`, `l2solo-rust-economy-verified`
- Lean: module `crates/l2-economy-lean/EconomyLean/Proofs.lean`; status `proven`; theorems `EconomyLean.Proofs.transfer_adena_spec`, `EconomyLean.Proofs.split_stack_spec`, `EconomyLean.Proofs.merge_stacks_spec`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/economy-adena-stack.json`
- Rust implementation: pureCore: `crates/l2-economy-verified/src/lib.rs::MAX_ADENA`, `crates/l2-economy-verified/src/lib.rs::MAX_STACK`, `crates/l2-economy-verified/src/lib.rs::transfer_adena`; runtime: `crates/l2-server/src/persistence.rs::tx_add_item`, `crates/l2-server/src/persistence.rs::tx_debit_adena`, `crates/l2-server/src/persistence.rs::sell_to_npc`, `crates/l2-server/src/persistence.rs::settle_player_trade`, `crates/l2-server/src/game_server/warehouse.rs::on_warehouse_deposit`, `crates/l2-server/src/game_server/shop.rs::on_purchase`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/EconomyNative.js`; symbols `MAX_ADENA`, `MAX_STACK`, `WAREHOUSE_DEPOSIT_FEE_PER_SLOT`, `mergeStacks`, `splitStack`, `transferAdena`, `warehouseDeposit`, `warehouseDepositFee`, `warehouseWithdraw`
- Data audit: economy-adena-stack.json transfer vectors: zero amount, underflow, sender/receiver over MAX_ADENA, receiver overflow at cap, exact cap fill, mid transfer, full-balance moves and from-zero boundaries; provenance from EconomyNative MAX_ADENA and the verified core.
- Gap status: `partial` - transfer_adena_spec proves the pure transfer conservation and caps; vectors pin the boundary matrix. Remaining runtime gaps: aggregate multi-row wallet cap (per-row enforcement only), SQL settlement reimplementation, transfer_adena wired only to bot COW state (issue 340), and pickup claim-before-award conservation (D2-8, issue 338).
- Issue: [#338](https://github.com/TON14/L2Solo/issues/338)
- Cross domains: D5

##### `stack.split_merge_cap` - Stack split and merge conservation with wire caps

- Rule mapping: registry rule `stack.split_merge_cap`
- Area: Adena, items and stacks
- In scope: yes
- Formula: split_stack(current, take) valid iff 0 < take <= current <= MAX_STACK -> {first: current - take, second: take}; merge_stacks(dst, src, max_stack) valid iff 0 < max_stack <= MAX_STACK && dst <= max_stack && src <= MAX_STACK; moved = min(src, max_stack - dst) -> {first: dst + moved, second: src - moved}
- Model: l2-economy-verified split_stack/merge_stacks + EconomyLean.Proofs.split_stack_spec/merge_stacks_spec: no underflow/overflow, exact conservation, MAX_STACK/max_stack bounds; caller row-selection edges tested-only.
- C4 authority: C4 signed-32 item stack wire cap and stack split/merge conservation; pre-cutover L2Solo JS EconomyNative/Backpack parity reference; pure-core split_stack_spec/merge_stacks_spec
- Semantic owner: l2-economy-verified (stack pure core) + l2-server persistence/craft/warehouse/trade/private-store runtime; row owner: m3-d2
- Public citations: `l2solo-js-database-player-warehouse`, `l2solo-js-economy-native`, `l2solo-rust-economy-verified`
- Lean: module `crates/l2-economy-lean/EconomyLean/Proofs.lean`; status `proven`; theorems `EconomyLean.Proofs.transfer_adena_spec`, `EconomyLean.Proofs.split_stack_spec`, `EconomyLean.Proofs.merge_stacks_spec`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/economy-adena-stack.json`
- Rust implementation: pureCore: `crates/l2-economy-verified/src/lib.rs::MAX_STACK`, `crates/l2-economy-verified/src/lib.rs::split_stack`, `crates/l2-economy-verified/src/lib.rs::merge_stacks`; runtime: `crates/l2-server/src/persistence.rs::tx_add_item`, `crates/l2-server/src/persistence.rs::tx_consume_item`, `crates/l2-server/src/persistence.rs::warehouse_deposit_batch`, `crates/l2-server/src/persistence.rs::warehouse_withdraw_batch`, `crates/l2-server/src/persistence.rs::settle_player_trade`, `crates/l2-server/src/persistence.rs::buy_items_from_live_private_store`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/DatabasePlayerWarehouse.js`, `src/GameServer/EconomyNative.js`; symbols `MAX_ADENA`, `MAX_STACK`, `WAREHOUSE_DEPOSIT_FEE_PER_SLOT`, `computeDepositFee`, `deductAdenaFee`, `mergeStacks`, `splitStack`, `transferAdena`, `transferPlayerWarehouseBatch`, `warehouseDeposit`, `warehouseDepositFee`, `warehouseWithdraw`
- Data audit: economy-adena-stack.json split vectors (zero/underflow/MAX_STACK boundaries, full split) and merge vectors (fill, leftover, max_stack 0/over MAX_STACK, dst > max_stack, src over MAX_STACK, exact fill at MAX_STACK, zero source); provenance from EconomyNative/caps and the verified core.
- Gap status: `closed` - Pure split/merge arithmetic is proved and vector-pinned. Remaining caller-level conventions are recorded under item.stackable_semantics, item.pet_locked_guards (merge keys, pet metadata, issue 337), inventory.slot_accounting and trade.capacity_guards/trade.settlement_conservation; no confirmed split/merge arithmetic bug.
- Issue: none
- Cross domains: D5, D7

##### `warehouse.deposit_fee` - Personal warehouse deposit fee (30 Adena per deposited line)

- Rule mapping: registry rule `warehouse.deposit_fee`
- Area: Warehouse and fees
- In scope: yes
- Formula: fee = slot_count * 30 (valid iff slot_count <= floor(MAX_ADENA / 30); otherwise overflow -> refused); totalFee = slot_count * fee_per_slot with canonical fee_per_slot = 30; owned Adena minus Adena deposited in the batch >= totalFee before any move
- Model: l2-economy-verified warehouse_deposit_fee/warehouse_deposit + EconomyLean.Proofs.warehouse_deposit_fee_spec/warehouse_deposit_spec: fee = slot_count * 30 <= MAX_ADENA and exact Adena/item accounting; SQL runtime tested-only.
- C4 authority: C4/L2J Lisvus warehouse deposit fee of 30 Adena per line (canonical dialog citation pending); pre-cutover L2Solo JS EconomyNative/DatabasePlayerWarehouse as parity reference; pure fee/deposit proved in l2-economy-lean
- Semantic owner: l2-economy-verified (warehouse pure core) + l2-server persistence/warehouse runtime; row owner: m3-d2
- Public citations: `l2solo-js-database-player-warehouse`, `l2solo-js-economy-native`, `l2solo-rust-economy-verified`
- Lean: module `crates/l2-economy-lean/EconomyLean/Proofs.lean`; status `proven`; theorems `EconomyLean.Proofs.warehouse_deposit_fee_spec`, `EconomyLean.Proofs.warehouse_deposit_spec`, `EconomyLean.Proofs.warehouse_withdraw_spec`, `EconomyLean.Proofs.deposit_then_withdraw_spec`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/warehouse.json`
- Rust implementation: pureCore: `crates/l2-economy-verified/src/lib.rs::WAREHOUSE_DEPOSIT_FEE_PER_SLOT`, `crates/l2-economy-verified/src/lib.rs::warehouse_deposit_fee`, `crates/l2-economy-verified/src/lib.rs::warehouse_deposit`; runtime: `crates/l2-server/src/persistence.rs::compute_wh_deposit_fee`, `crates/l2-server/src/persistence.rs::warehouse_deposit_batch`, `crates/l2-server/src/game_server/warehouse.rs::on_warehouse_deposit`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/DatabasePlayerWarehouse.js`, `src/GameServer/EconomyNative.js`; symbols `MAX_ADENA`, `MAX_STACK`, `WAREHOUSE_DEPOSIT_FEE_PER_SLOT`, `computeDepositFee`, `deductAdenaFee`, `mergeStacks`, `splitStack`, `transferAdena`, `transferPlayerWarehouseBatch`, `warehouseDeposit`, `warehouseDepositFee`, `warehouseWithdraw`
- Data audit: warehouse.json fee vectors: 0/1/5/100/1000 lines, exact floor(MAX_ADENA/30) boundary, first overflowing line and MAX_ADENA; deposit vectors pin exact fee debit and Adena-deposit line accounting; provenance from JS 30-Adena constant and verified core.
- Gap status: `partial` - Fee and deposit accounting are proved for the pure core and pinned by vectors. Residual gaps: the SQL persistence path reimplements the proven warehouse_deposit/warehouse_withdraw helpers (D2-7, issue 340), and the canonical public C4 fee citation for the 30-Adena per-slot fee is still pending; SQL runtime remains tested-only.
- Issue: [#340](https://github.com/TON14/L2Solo/issues/340)
- Cross domains: D4
- Plan: Wire or prove SQL equivalence with the proven warehouse deposit/withdraw helpers (issue 340); pin the canonical public C4 30-Adena deposit-fee citation; keep the fee/conservation vectors green.

##### `warehouse.deposit_withdraw_conservation` - Warehouse deposit/withdraw item and Adena conservation

- Rule mapping: registry rule `warehouse.deposit_withdraw_conservation`
- Area: Warehouse and fees
- In scope: yes
- Formula: deposit(state, item_count, fee): valid iff item_count > 0 && invAdena <= MAX_ADENA && whAdena <= MAX_ADENA && invItem <= MAX_STACK && whItem <= MAX_STACK && fee <= invAdena && item_count <= invItem && item_count <= MAX_STACK - whItem -> {invAdena - fee, whAdena, invItem - item_count, whItem + item_count}; withdraw(state, item_count): valid iff item_count > 0 && caps hold && item_count <= whItem && item_count <= MAX_STACK - invItem -> {invAdena, whAdena, invItem + item_count, whItem - item_count}; invariants invItem + whItem conserved, invAdena + fee conserved on deposit, Adena unchanged on withdrawal
- Model: l2-economy-verified warehouse_deposit/warehouse_withdraw + EconomyLean.Proofs.warehouse_deposit_spec/warehouse_withdraw_spec/deposit_then_withdraw_spec: item conservation, exact fee accounting, caps and round-trip conservation; SQL runtime tested-only.
- C4 authority: C4 warehouse deposit/withdraw mechanics (item and Adena conservation); pre-cutover L2Solo JS warehouse transaction as parity reference; pure core proved in l2-economy-lean
- Semantic owner: l2-economy-verified (warehouse pure core) + l2-server persistence/warehouse runtime; row owner: m3-d2
- Public citations: `l2solo-js-database-player-warehouse`, `l2solo-js-economy-native`, `l2solo-rust-economy-verified`
- Lean: module `crates/l2-economy-lean/EconomyLean/Proofs.lean`; status `proven`; theorems `EconomyLean.Proofs.warehouse_deposit_fee_spec`, `EconomyLean.Proofs.warehouse_deposit_spec`, `EconomyLean.Proofs.warehouse_withdraw_spec`, `EconomyLean.Proofs.deposit_then_withdraw_spec`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/warehouse.json`
- Rust implementation: pureCore: `crates/l2-economy-verified/src/lib.rs::warehouse_deposit`, `crates/l2-economy-verified/src/lib.rs::warehouse_withdraw`; runtime: `crates/l2-server/src/persistence.rs::warehouse_deposit_batch`, `crates/l2-server/src/persistence.rs::warehouse_withdraw_batch`, `crates/l2-server/src/game_server/warehouse.rs::on_warehouse_deposit`, `crates/l2-server/src/game_server/warehouse.rs::on_warehouse_withdraw`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/DatabasePlayerWarehouse.js`, `src/GameServer/EconomyNative.js`; symbols `MAX_ADENA`, `MAX_STACK`, `WAREHOUSE_DEPOSIT_FEE_PER_SLOT`, `computeDepositFee`, `deductAdenaFee`, `mergeStacks`, `splitStack`, `transferAdena`, `transferPlayerWarehouseBatch`, `warehouseDeposit`, `warehouseDepositFee`, `warehouseWithdraw`
- Data audit: warehouse.json deposit/withdraw/round-trip vectors: base deposit, fee-only line, zero/over-inventory items, fee > Adena, zero fee, near-cap accept/overflow, over-MAX inputs, withdrawal partial/full/over, and deposit-then-withdraw conservation; provenance from EconomyNative/DatabasePlayerWarehouse and verified core. Personal warehouse capacity/admission boundaries are pinned by warehouse-capacity.json under warehouse.capacity.
- Gap status: `partial` - Pure deposit/withdraw/round-trip conservation and caps are proved and vector-pinned. Remaining gaps: SQL runtime reimplementation (proven warehouse_deposit/withdraw helpers are unused by l2-server, issue 340), legacy non-stackable row slot counting (inventory.slot_accounting), pet-locked/active-trade admission guards (issue 337). Personal warehouse capacity, Expand Storage 1371, ExStorageMaxCount and admission are covered by warehouse.capacity (issue 319); canonical C4 fee citation still pending.
- Issue: [#340](https://github.com/TON14/L2Solo/issues/340)
- Cross domains: D4, D5

##### `warehouse.capacity` - Personal warehouse capacity and ExStorageMaxCount (C4 race base + Expand Storage 1371)

- Rule mapping: registry rule `warehouse.capacity`
- Area: Warehouse and fees
- In scope: yes
- Formula: capacity(race, expandStorageLevel) = (race == 4 ? 120 : 100) + clamp(expandStorageLevel, 0, 8) * 6 (max 148 non-dwarf / 168 dwarf); effectiveCapacity = legacyPlayerWarehouseSlots ?? capacity; warehouseDepositFits(capacity, occupied, newSlots) = (newSlots == 0) || (occupied + newSlots <= capacity); inventoryWithdrawFits(inventoryCapacity(race, expandInventoryLevel), occupied, newSlots) = (newSlots == 0) || (occupied + newSlots <= capacity); ExStorageMaxCount = [inventoryCapacity(race, 1372 level), effectiveCapacity, 20 + 6*clamp(1371, 0, 8), 3 + (race == 4 ? 1 : 0) + clamp(1370, 0, 8), 4 + (race == 4 ? 1 : 0) + clamp(1370, 0, 8), 50 + 6*clamp(1368, 0, 8), 50 + 6*clamp(1369, 0, 8)]
- Model: C4Spec/Warehouse.lean exact integer model of clamp, race base, 6-per-level capacity, 148/168 maxima, monotonicity, legacy override, ExStorageMaxCount composition and deposit/withdraw admission; C4Spec/Proofs/Warehouse.lean adds 47 audited theorems. Rust pure helpers in l2-server/src/warehouse_limits.rs mirror the model; INI parsing, i32 skill reads and SQLite row counts are tested-only through warehouse-capacity.json and Rust tests.
- C4 authority: C4 public authority: L2J Lisvus getWareHouseLimit/PcWarehouse.validateCapacity/Expand Storage 1371 whLimit/Config warehouse bases > C4 patch-notes Expand Storage table > pre-cutover L2Solo JS parity reference (player 300 policy recorded as divergence)
- Semantic owner: l2-server warehouse_limits pure helper + warehouse/persistence/private-store/config runtime (capacity consumer); row owner: m3-warehouse
- Public citations: `l2hub-c4-skill-1371-expand-storage`, `l2solo-js-default-config`, `l2solo-js-inventory-limits`, `l2solo-js-personal-warehouse-limits`, `l2solo-js-private-store-limits`, `l2solo-js-response-index`, `lisvus-config`, `lisvus-pc-warehouse`, `lisvus-pc-warehouse-limit`, `lisvus-skills-xml-1300-1399`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Warehouse.lean`; status `proven`; theorems `C4Spec.Proofs.Warehouse.clampExpandLevel_le_eight`, `C4Spec.Proofs.Warehouse.clampExpandLevel_known`, `C4Spec.Proofs.Warehouse.clampExpandLevel_mono`, `C4Spec.Proofs.Warehouse.warehouseCapacity_eq_at`, `C4Spec.Proofs.Warehouse.warehouseCapacity_def`, `C4Spec.Proofs.Warehouse.warehouseCapacity_nonDwarf_zero`, `C4Spec.Proofs.Warehouse.warehouseCapacity_dwarf_zero`, `C4Spec.Proofs.Warehouse.warehouseCapacity_nonDwarf_max`, `C4Spec.Proofs.Warehouse.warehouseCapacity_dwarf_max`, `C4Spec.Proofs.Warehouse.warehouseCapacity_clamped_high`, `C4Spec.Proofs.Warehouse.warehouseCapacity_negative_level`, `C4Spec.Proofs.Warehouse.warehouseCapacity_bounds`, `C4Spec.Proofs.Warehouse.warehouseCapacity_nonDwarf_bounds`, `C4Spec.Proofs.Warehouse.warehouseCapacity_dwarf_bounds`, `C4Spec.Proofs.Warehouse.warehouseCapacity_monotone`, `C4Spec.Proofs.Warehouse.warehouseCapacityAt_step`, `C4Spec.Proofs.Warehouse.effectiveWarehouseCapacity_none`, `C4Spec.Proofs.Warehouse.effectiveWarehouseCapacity_some`, `C4Spec.Proofs.Warehouse.legacyWarehouseSlotsValid_known`, `C4Spec.Proofs.Warehouse.warehouseDepositFits_iff`, `C4Spec.Proofs.Warehouse.warehouseDepositFits_merge`, `C4Spec.Proofs.Warehouse.warehouseDepositFits_new_row_iff`, `C4Spec.Proofs.Warehouse.warehouseDepositFits_new_row_at_capacity`, `C4Spec.Proofs.Warehouse.warehouseDepositFits_mono_capacity`, `C4Spec.Proofs.Warehouse.inventoryWithdrawFits_merge`, `C4Spec.Proofs.Warehouse.inventoryWithdrawFits_new_row_at_capacity`, `C4Spec.Proofs.Warehouse.inventoryCapacity_bounds`, `C4Spec.Proofs.Warehouse.inventoryCapacity_max`, `C4Spec.Proofs.Warehouse.clanWarehouseLimit_bounds`, `C4Spec.Proofs.Warehouse.clanWarehouseLimit_known`, `C4Spec.Proofs.Warehouse.exStorageMaxCount_inventory`, `C4Spec.Proofs.Warehouse.exStorageMaxCount_warehouse`, `C4Spec.Proofs.Warehouse.exStorageMaxCount_clanWarehouse`, `C4Spec.Proofs.Warehouse.exStorageMaxCount_privateSell`, `C4Spec.Proofs.Warehouse.exStorageMaxCount_privateBuy`, `C4Spec.Proofs.Warehouse.exStorageMaxCount_dwarfRecipe`, `C4Spec.Proofs.Warehouse.exStorageMaxCount_commonRecipe`, `C4Spec.Proofs.Warehouse.exStorageMaxCount_human_default`, `C4Spec.Proofs.Warehouse.exStorageMaxCount_dwarf_expanded`, `C4Spec.Proofs.Warehouse.exStorageMaxCount_legacy_override`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/warehouse-capacity.json`
- Rust implementation: pureCore: `crates/l2-server/src/warehouse_limits.rs::personal_warehouse_capacity`, `crates/l2-server/src/warehouse_limits.rs::effective_personal_warehouse_capacity`, `crates/l2-server/src/warehouse_limits.rs::legacy_player_warehouse_slots_valid`, `crates/l2-server/src/warehouse_limits.rs::warehouse_deposit_fits`, `crates/l2-server/src/warehouse_limits.rs::inventory_withdraw_fits`, `crates/l2-server/src/warehouse_limits.rs::inventory_capacity`, `crates/l2-server/src/warehouse_limits.rs::clan_warehouse_limit`, `crates/l2-server/src/warehouse_limits.rs::private_sell_limit`, `crates/l2-server/src/warehouse_limits.rs::private_buy_limit`, `crates/l2-server/src/warehouse_limits.rs::recipe_limit`, `crates/l2-server/src/warehouse_limits.rs::ex_storage_max_count`; runtime: `crates/l2-server/src/persistence.rs::tx_inventory_slot_limit`, `crates/l2-server/src/persistence.rs::warehouse_deposit_batch`, `crates/l2-server/src/persistence.rs::warehouse_withdraw_batch`, `crates/l2-server/src/game_server/warehouse.rs::on_warehouse_deposit`, `crates/l2-server/src/game_server/warehouse.rs::on_warehouse_withdraw`, `crates/l2-server/src/game_server/private_store.rs::send_ex_storage_max_count`, `crates/l2-server/src/config.rs::build_server_config`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `config/default.ini`, `src/GameServer/Inventory/InventoryLimits.js`, `src/GameServer/Network/Response/index.js`, `src/GameServer/PrivateStoreLimits.js`, `src/GameServer/Warehouse/PersonalWarehouseLimits.js`; symbols `EXPAND_TRADE`, `HITFLAG_USESS`, `MAX_CAPACITY`, `SOULSHOT_GRADES`, `capacity`, `clanCapacity`, `exStorageMaxCount`, `forActor`, `isPlayer`, `playerCapacity`, `playerWarehouseSlots`, `skillLevel`, `skillStarted`, `soulshotFlags`, `soulshotGrade`, `tradeLimit`
- Data audit: warehouse-capacity.json pins C4 capacity samples for races {0,1,2,3,4,5,7,-1} and Expand Storage 1371 levels {-1,0,1,2,4,8,9} (100/120 bases and 148/168 maxima), legacy override cases (1, 300, 1000), a recorded pre-cutover JS player-default 300 divergence vector, ExStorageMaxCount 7-field composition for human/dwarf default/expanded/mixed/clamped cases, and deposit/withdraw exact-capacity/merge/legacy-over-capacity admission boundaries. Capacity/ExStorage components are cross-checked against real PersonalWarehouseLimits.forActor/playerCapacity, InventoryLimits.capacity and PrivateStoreLimits.tradeLimit; the 13 admission vectors use reference_formula from the proved C4Spec/Warehouse model and are not JS-replayed.
- Gap status: `partial` - D2-4 personal warehouse capacity, Expand Storage 1371, ExStorageMaxCount fields, deposit/withdraw pure admission and the playerWarehouseSlots config/default policy are implemented, C4Spec-proved (47 theorems) and vector/test-covered; issue 319 tracks the D2-4 PR. Remaining residual: native clan warehouse runtime absent (D2-9, cross-link issues 339/291; ExStorage clan field matches the C4/JS packet 20+6*1371), SQL row-count/config reading tested-only, and pre-cutover JS default 300 retained only as an explicit 1..=1000 legacy override.
- Issue: [#319](https://github.com/TON14/L2Solo/issues/319)

##### `inventory.capacity` - Inventory slot capacity (80/100 base plus 6 per Expand Inventory level)

- Rule mapping: registry rule `inventory.capacity`
- Area: Inventory capacity, weight and slots
- In scope: yes
- Formula: capacity(race, expandInventoryLevel) = (race == 4 ? 100 : 80) + clamp(expandInventoryLevel, 0, 8) * 6; MAX_CAPACITY = capacity(4, 8) = 148
- Model: Inventory capacity formula is pinned by inventory-capacity.json vectors cross-checked against real InventoryLimits.capacity/MAX_CAPACITY; ExStorageMaxCount composition is modeled in C4Spec/Warehouse.lean under warehouse.capacity (the inventory formula itself is not a separate Lean rule here).
- C4 authority: C4 inventory capacity table (80/100 base + 6 per Expand Inventory level, max 128/148) as recorded in D2 discovery; pre-cutover L2Solo JS InventoryLimits as parity reference
- Semantic owner: l2-server packets/persistence/private-store/shop/warehouse runtime (capacity consumer); row owner: m3-d2
- Public citations: `l2hub-c4-skill-1372-expand-inventory`, `l2solo-js-inventory-limits`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/inventory-capacity.json`
- Rust implementation: pureCore: `crates/l2-server/src/game_server/packets.rs::inventory_limit`; runtime: `crates/l2-server/src/persistence.rs::tx_inventory_slot_limit`, `crates/l2-server/src/game_server/private_store.rs::send_ex_storage_max_count`, `crates/l2-server/src/game_server/shop.rs::on_purchase`, `crates/l2-server/src/game_server/ground_items.rs::execute_pickup_now`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Inventory/InventoryLimits.js`; symbols `MAX_CAPACITY`, `capacity`, `forActor`
- Data audit: inventory-capacity.json vectors: races 0/1/2/3/4/5/7 and string/null races, skill levels -1/0/1/2/4/8/9/8.5/string/null, dwarf vs non-dwarf and MAX_CAPACITY 148; cross-checked against real InventoryLimits.capacity.
- Gap status: `closed` - Inventory capacity formula matches C4/JS exactly (clamp 0..8, race 4 dwarf, +6/level) and MAX_CAPACITY = 148; vectors pin the matrix. C4 patch-notes URL remains pending; public C4 skill 1372 citation added. ExStorageMaxCount warehouse field follows warehouse.capacity (C4 formula or legacy override) and the clan field matches the JS packet 20+6*1371 with no native clan warehouse runtime (issue 339).
- Issue: none
- Cross domains: D3, D5

##### `trade.capacity_guards` - Player trade receiver capacity projection and give-away allowance

- Rule mapping: registry rule `trade.capacity_guards`
- Area: Trade escrow, settlement and conservation
- In scope: yes
- Formula: projectedRows = remainingRows + incomingNewRows; slotsOk = projectedRows <= max(slotLimit, currentRows); projectedLoad = currentLoad - outgoingLineLoad + incomingLineLoad; weightOk = !isFinite(maxLoad) || projectedLoad <= max(maxLoad, currentLoad); stackOk = every incoming stackable line merged into its delivery target (lowest-id remaining row matching (selfId, enchant) with equipped = 0 and pet metadata IS NULL) stays <= MAX_STACK; settlementFailure(a, b) = slots if either side !slotsOk, else weight if either side !weightOk, else stack if either side !stackOk, else none
- Model: C4Spec/Trade.lean exact integer/rational model of slotsAllowed, remainingRowCount, weightAllowed and stackMergeAllowed; C4Spec/Proofs/Trade.lean adds 21 audited theorems. Runtime f64 load, SQLite slot-limit lookups and SQL delivery-target selection are tested-only through trade-capacity.json vectors (cross-checked against real BotTradeService.inventoryCapacity with recorded divergences).
- C4 authority: C4 inventory capacity/weight/stack rules (80/100 + Expand Inventory 1372, item mass, MAX_STACK) and pre-cutover L2Solo JS BotTradeService.inventoryCapacity as parity reference; delivery-target SQL rule for stack merge projection
- Semantic owner: l2-items-core (trade_capacity pure projection) + l2-server persistence trade settlement runtime; row owner: m3-trade-capacity
- Public citations: `l2solo-js-bot-trade-service`, `l2solo-js-inventory-limits`, `l2solo-rust-economy-verified`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Trade.lean`; status `proven`; theorems `C4Spec.Proofs.Trade.slotsAllowed_eq`, `C4Spec.Proofs.Trade.slotsAllowed_imp_le_max`, `C4Spec.Proofs.Trade.slotsAllowed_of_le_limit`, `C4Spec.Proofs.Trade.slotsAllowed_under_limit_iff`, `C4Spec.Proofs.Trade.slotsAllowed_over_limit_iff`, `C4Spec.Proofs.Trade.slotsAllowed_giveaway_over_limit`, `C4Spec.Proofs.Trade.slotsAllowed_freed_row`, `C4Spec.Proofs.Trade.slotsAllowed_full_bag_new_row`, `C4Spec.Proofs.Trade.remainingRowCount_full`, `C4Spec.Proofs.Trade.remainingRowCount_partial`, `C4Spec.Proofs.Trade.remainingRowCount_le_one`, `C4Spec.Proofs.Trade.weightAllowed_eq`, `C4Spec.Proofs.Trade.weightAllowed_under_limit_iff`, `C4Spec.Proofs.Trade.weightAllowed_over_limit_iff`, `C4Spec.Proofs.Trade.weightAllowed_giveaway_over_limit`, `C4Spec.Proofs.Trade.weightAllowed_overweight_cannot_get_heavier`, `C4Spec.Proofs.Trade.weightAllowed_neutral_equal`, `C4Spec.Proofs.Trade.weightAllowed_mono_current`, `C4Spec.Proofs.Trade.stackMergeAllowed_eq`, `C4Spec.Proofs.Trade.stackMergeAllowed_overflow`, `C4Spec.Proofs.Trade.stackMergeAllowed_known_values`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/trade-capacity.json`
- Rust implementation: pureCore: `crates/l2-items-core/src/trade_capacity.rs::project_trade_receiver_capacity`, `crates/l2-items-core/src/trade_capacity.rs::combine_trade_capacity_failures`; runtime: `crates/l2-server/src/persistence.rs::settle_player_trade`, `crates/l2-server/src/persistence.rs::tx_inventory_slot_limit`, `crates/l2-server/src/game_server/trade.rs::on_trade_done`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Bot/BotTradeService.js`, `src/GameServer/Inventory/InventoryLimits.js`; symbols `MAX_CAPACITY`, `capacity`, `finishCommit`, `forActor`, `inventoryCapacity`, `prepareCommit`, `transferEntries`, `validateLine`
- Data audit: trade-capacity.json has 30 vectors: normal in-limit/at-limit trades, exact/over weight, overweight give-away and equal-weight swap, finite-zero/NaN/Infinity maxLoad edges, over-capacity give-away (83-row sender, 82-row over-limit neutral merge, 80-row partial-stack and growth checks, duplicate stack rows), duplicate stack target/overflow, enchanted stack keys and equipped/pet metadata delivery-target eligibility (JS divergence recorded), dwarf 100 and Expand Inventory Lv2 92 slot limits, and two-receiver error priority; JS-aligned vectors are cross-checked against real BotTradeService.inventoryCapacity and divergent vectors against the recorded JS output.
- Gap status: `partial` - D2-5 fixed in feat/c4-trade-capacity: over-capacity/overweight give-away is admitted when projected rows <= max(slotLimit, currentRows) and projected load <= max(maxLoad, currentLoad); raw-row projection, delivery-target (selfId, enchant, equipped=0, pet metadata NULL) stack projection, non-finite/zero maxLoad edges and slots -> weight -> stack error priority are aligned. Enchant/equipped/pet metadata projection and bot-vs-player policy divergences are documented. Trade offer eligibility, escrow lifecycle and settlement conservation are covered by trade.item_eligibility/trade.escrow_lifecycle/trade.settlement_conservation. Remaining trade settlement conservation modelling stays in the D2.trade-escrow open-gap row; D2-12 policy decision recorded in knownDivergences. Issue 320 remains open for merge/verification tracking; residual D2-12 policy deltas (issue 360) and the recorded JS selfId-only stack-key divergence keep this rule partial rather than closed.
- Issue: [#320](https://github.com/TON14/L2Solo/issues/320)
- Plan: Keep the give-away allowance and delivery-consistent stack projection; close issue 320 when the fix/verification merges; resolve the D2-12 bot-vs-player policy deltas (issue 360) and keep the JS selfId-only stack-key divergence documented.

##### `shop.sell_price_and_guards` - NPC sale price and sell eligibility guards

- Rule mapping: registry rule `shop.sell_price_and_guards`
- Area: Shops, prices and tax
- In scope: yes
- Formula: npcBuyPrice(basePrice) = basePrice <= 0 ? 0 : max(1, floor(basePrice / 2)); canSell(item) iff item exists && amount > 0 && selfId != 57 && selfId not in {5789,5790} && selfId not in 6834..6841 && kind != Other.Quest && class2 != 3 && !petLocked && !equipped; line payout = npcBuyPrice(basePrice); line/total payout <= i32::MAX; no sale tax
- Model: C4Lean.Proofs.npc_buy_price_spec proves 0 for non-positive base and [1, base] bounds for positive base (plus helper properties); exact max(1, floor(base/2)) is tested-only and pinned by shop-sell.json vectors and runtime unit tests.
- C4 authority: C4 NPC sell price (half the datapack price, minimum 1 for positive prices, 0 for non-positive) and item eligibility from C4 taxonomy; pre-cutover L2Solo JS NpcSellRules as parity reference; npc_buy_price_spec proves bounds
- Semantic owner: l2-c4-rules-verified (npc_buy_price pure core) + l2-server shop/persistence sell runtime; row owner: m3-d2
- Public citations: `l2solo-js-c4-beginner-shots`, `l2solo-js-c4-rules-native`, `l2solo-js-npc-sell-rules`, `l2solo-rust-c4-rules-verified`
- Lean: module `crates/l2-c4-rules-lean/C4Lean/Proofs.lean`; status `proven`; theorems `C4Lean.Proofs.npc_buy_price_spec`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/shop-sell.json`
- Rust implementation: pureCore: `crates/l2-c4-rules-verified/src/lib.rs::npc_buy_price`; runtime: `crates/l2-server/src/game_server/shop.rs::can_sell_item`, `crates/l2-server/src/game_server/shop.rs::sell_unit_price`, `crates/l2-server/src/game_server/shop.rs::build_sell_rows_and_map`, `crates/l2-server/src/game_server/shop.rs::on_sell`, `crates/l2-server/src/persistence.rs::sell_to_npc`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/C4RulesNative.js`, `src/GameServer/Items/C4BeginnerShots.js`, `src/GameServer/Items/NpcSellRules.js`; symbols `SOULSHOT`, `SPIRITSHOT`, `calcResurrectRestorePct`, `canSell`, `deathExpLossBps`, `isRestricted`, `npcBuyPrice`, `rows`, `servitorExpPenaltyPct`
- Data audit: shop-sell.json price vectors (0, negative, 1..5, 99..101, 163202, 999999, 48800000, 2147483646/7) and canSell eligibility vectors (normal items, Adena 57, beginner shots 5789/5790, regalia 6834/6835/6841/6842, Other.Quest, class2 3, pet-locked, equipped, zero/negative base); cross-checked against real NpcSellRules.
- Gap status: `partial` - Price bounds are proved (npc_buy_price_spec) and price/eligibility vectors match real JS NpcSellRules. Remaining gaps: pet-locked guard inconsistency in can_sell_item/sell_to_npc (D2-6, issue 337), native 250 vs JS 148 sell-line cap (shop.buy_guards), sell_unit_price rounds base price before npc_buy_price while JS floors (no observed difference on integer data), and SQL stale-list/overflow guards tested-only. Castle shop purchase tax/treasury is covered by shop.castle_tax (issue 317); NPC sales remain untaxed.
- Issue: [#337](https://github.com/TON14/L2Solo/issues/337)
- Cross domains: D4, D8

##### `shop.castle_tax` - Castle shop tax quote, aggregate charge and treasury distribution

- Rule mapping: registry rule `shop.castle_tax`
- Area: Shops, prices and tax
- In scope: yes
- Formula: taxQuote(price, tax, limit) = floor(price * min(max(tax,0), max(limit,0)) / 100); rate = min(tax, taxLimitPct(strife)) with taxLimitPct = [15,5,25][strife]; displayPrice(base) = base + taxQuote(base, tax, limit); purchaseCharge(subtotal) = subtotal + taxQuote(subtotal, tax, limit) <= MAX_ADENA; tribute = (aden owned && aden != seller) ? taxQuote(tax, adenTax, limit) : 0; sellerCredit = min(tax - tribute, MAX_ADENA - sellerTreasury); adenCredit = min(tribute, MAX_ADENA - adenTreasury); quoteChanged = (owner/rate snapshot != current) including untaxed->taxed and taxed->untaxed
- Model: C4Spec.Economy defines Nat taxLimitPct/effectiveTaxPct/taxQuote/displayPrice/purchaseCharge/treasuryCredit/creditTreasury/shopTaxQuote/quoteChanged/adenTribute/distributeTax; C4Spec/Proofs/Economy.lean proves 29 audited theorems (floor bounds, 33-price display-vs-charge discrepancy, quote invalidation, per-treasury caps, tribute<=tax and total credit<=tax). Rust pure helpers in l2-siege-core/src/tax.rs mirror the model; the SQLite purchase transaction, wall-clock minute buckets and observer wiring are tested-only; no Aeneas refinement is claimed and Nat-domain edge behavior is recorded in knownDivergences.
- C4 authority: C4 castle tax via public L2J Lisvus Castle.setTaxPercent Strife ceilings (Dawn 25, Dusk 5, no owner 15), Castle.addToTreasury Aden share/MAX_ADENA cap and RequestBuyItem aggregate subtotal tax; pre-cutover L2Solo JS CastleFinance/CastleServices/BuyShop/Purchase/SevenSigns parity reference
- Semantic owner: l2-siege-core tax pure core + l2-server shop/persistence/living-world/observer runtime; row owner: m3-shop-tax
- Public citations: `l2solo-js-buy-shop`, `l2solo-js-castle-finance`, `l2solo-js-castle-services`, `l2solo-js-npc-sell-rules`, `l2solo-js-purchase`, `l2solo-js-seven-signs`, `l2solo-js-seven-signs-rules`, `lisvus-castle`, `lisvus-request-buy-item`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Economy.lean`; status `proven`; theorems `C4Spec.Proofs.Economy.taxLimitPct_known_values`, `C4Spec.Proofs.Economy.effectiveTaxPct_le_limit`, `C4Spec.Proofs.Economy.effectiveTaxPct_le_tax`, `C4Spec.Proofs.Economy.taxQuoteAtRate_le_price`, `C4Spec.Proofs.Economy.taxQuote_le_price`, `C4Spec.Proofs.Economy.taxQuote_zero_tax`, `C4Spec.Proofs.Economy.taxQuote_known_values`, `C4Spec.Proofs.Economy.displayPrice_eq`, `C4Spec.Proofs.Economy.display_price_rounding_discrepancy`, `C4Spec.Proofs.Economy.purchaseCharge_eq`, `C4Spec.Proofs.Economy.purchaseCharge_ge_subtotal`, `C4Spec.Proofs.Economy.purchaseCharge_ge_tax`, `C4Spec.Proofs.Economy.treasuryCredit_le_amount`, `C4Spec.Proofs.Economy.treasuryCredit_le_remaining`, `C4Spec.Proofs.Economy.creditTreasury_ge_current`, `C4Spec.Proofs.Economy.creditTreasury_le_max`, `C4Spec.Proofs.Economy.adenCreditFor_le_tribute`, `C4Spec.Proofs.Economy.adenTreasuryFor_le_max`, `C4Spec.Proofs.Economy.shopTaxQuote_none_of_no_owner`, `C4Spec.Proofs.Economy.shopTaxQuote_known_values`, `C4Spec.Proofs.Economy.quoteMatches_self`, `C4Spec.Proofs.Economy.quoteChanged_self`, `C4Spec.Proofs.Economy.distributeTax_tribute_le_tax`, `C4Spec.Proofs.Economy.distributeTax_sellerCredit_le_share`, `C4Spec.Proofs.Economy.distributeTax_adenCredit_le_tribute`, `C4Spec.Proofs.Economy.distributeTax_totalCredit_le_tax`, `C4Spec.Proofs.Economy.distributeTax_sellerTreasury_le_max`, `C4Spec.Proofs.Economy.distributeTax_adenTreasury_le_max_some`, `C4Spec.Proofs.Economy.distributeTax_no_tribute_for_none_aden`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/shop-tax.json`
- Rust implementation: pureCore: `crates/l2-siege-core/src/tax.rs::tax_limit_pct`, `crates/l2-siege-core/src/tax.rs::tax_quote`, `crates/l2-siege-core/src/tax.rs::display_price_at_rate`, `crates/l2-siege-core/src/tax.rs::purchase_charge`, `crates/l2-siege-core/src/tax.rs::shop_tax_quote`, `crates/l2-siege-core/src/tax.rs::quote_changed`, `crates/l2-siege-core/src/tax.rs::distribute_tax`; runtime: `crates/l2-server/src/game_server/shop.rs::handle_bypass_buy_shop`, `crates/l2-server/src/game_server/shop.rs::on_purchase`, `crates/l2-server/src/persistence.rs::purchase_from_npc_with_castle_finance`, `crates/l2-server/src/persistence.rs::load_castle_finance`, `crates/l2-server/src/persistence.rs::castle_tax_income_24h`, `crates/l2-server/src/game_server/living_world.rs::initialize`, `crates/l2-server/src/game_server/observer_bridge.rs::build_live`, `crates/l2-server/src/game_server/seven_signs.rs::strife`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Events/SevenSigns/Rules.js`, `src/GameServer/Events/SevenSigns/index.js`, `src/GameServer/Items/NpcSellRules.js`, `src/GameServer/Network/Request/Purchase.js`, `src/GameServer/Siege/CastleFinance.js`, `src/GameServer/Siege/CastleServices.js`, `src/GameServer/World/Generics/NpcBypasses/BuyShop.js`; symbols `MAX_ADENA`, `STARTING_TAX`, `STRIFE`, `VALIDATE`, `accessible`, `activeNpcShop`, `canSell`, `castleTax`, `consume`, `controls`, `creditTax`, `distributeTax`, `npcBuyPrice`, `purchase`, `purchaseList`, `purchaseTaxedShop`, `rows`, `setTax`, `shopTaxes`, `strife`, `taxLimit`, `taxQuote`, `territoryTax`, `treasury`
- Data audit: shop-tax.json has 50 vectors: 6 Seven Signs Strife tax ceilings, 11 taxQuote/display floor cases (0/1/33/100/163202/MAX with tax limits 5/15/25), 6 per-item display vs aggregate charge matrices (including 33x2=74 vs 75 and Short Sword 883x3=3045 vs 3046), 9 quote owner/tax/limit state transitions, 9 Aden tribute/cap distributions, 8 purchase-charge cap boundaries (MAX_ADENA 1,867,377,085/086), and 1 untaxed NPC-sale control. Expected values come from the pre-cutover JS formulas and are cross-checked in the generator against real CastleFinance/CastleServices/SevenSigns Rules/NpcSellRules modules; no expected value calls Rust.
- Gap status: `partial` - D2-1 native shop tax/treasury path is implemented: per-item display tax, aggregate charge, quote snapshot and invalidation (owner/tax/Strife limit/range), treasury and Aden tribute caps, atomic persistence in castle_sieges/castle_tax_income, in-memory castle updates and observer taxRate/treasury/taxIncome24h reporting. Native buy-guard admission and purchase-cost bounds are covered by shop.buy_guards. Remaining gaps: native has no castle-service setTax/treasury-spend dialog (tax state is seeded at STARTING_TAX 15 and loaded/updated via state+persistence), castle ownership/schedule persistence remains in-memory (pre-existing), and NPC sales stay untaxed by design; shop buy-guard/price-resolution registration and canonical shop data audit remain in the residual D2 shops open-gap row. Residual/documentation notes: JS CastleServices.near is a 3D <=250 no-merchant check vs native is_nearby_npc_talk 300/|dz|<=300 require_merchant; JS transactionBusy/castleServicePending/characterLeaving checks are absent natively; malformed-packet guard order/messages differ (see knownDivergences); C4Spec/Economy is unrefined Nat-domain with Some-0 owner, taxLimit>100 and observer is_some edge differences; malformed castle_sieges state is reset on write.
- Issue: [#317](https://github.com/TON14/L2Solo/issues/317)
- Cross domains: D4, D8

##### `item.stackable_semantics` - Item stackable flag semantics (explicit flags, strict vs permissive defaults, merge keys)

- Rule mapping: registry rule `item.stackable_semantics`
- Area: Item data invariants
- In scope: yes
- Formula: strictStackable(explicit) = explicit === true (hot ItemWireMeta/Item, JS Item.fetchStackable and BackgroundDropResolver item snapshots, native is_stackable_strict); permissiveStackable(explicit) = explicit !== false (native ItemTemplate::is_stackable / StaticWorldData::is_item_stackable and JSON loader flag; unknown items default stackable); rowAmountValid(stackable, amount) = stackable ? amount >= 1 : amount === 1; mergeCompatible(a,b) = a.selfId == b.selfId && a.enchant == b.enchant && a.petMeta == b.petMeta
- Model: C4Spec/Items.lean models the strict default (hotStackable/coldStackable, missing -> false), the permissive native fallback (nonStrictStackable, missing -> true), explicit override, row amount and merge-key predicates (14 audited theorems). item-rules.json pins the flag matrix (hot/cold strict + permissive) and eight sampled data rows (Adena 57, potion 1060, soulshot 1463, pet collar 2375, seal 3870, shield 18, regalia 6834/6841); item-data-invariants.json carries the census.
- C4 authority: C4 item data stackable/normal semantics > pre-cutover L2Solo JS and data/Items catalogs; canonical C4 stackable/price/weight reconciliation (D2-11, issue 359) remains a residual audit, not a confirmed mismatch
- Semantic owner: l2-world-data ItemTemplate stackable helpers + l2-server data_loader/item wire/ground/craft consumers; row owner: cov-d2
- Public citations: `l2solo-data-items-tree`, `l2solo-js-background-drop-resolver`, `l2solo-js-backpack`, `l2solo-js-bot-trade-service`, `l2solo-js-item`, `l2solo-js-item-template-index`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Items.lean`; status `proven`; theorems `C4Spec.Proofs.Items.hotStackable_missing_false`, `C4Spec.Proofs.Items.coldStackable_missing_false`, `C4Spec.Proofs.Items.hotStackable_coldStackable_missing`, `C4Spec.Proofs.Items.rowAmountValid_known_values`, `C4Spec.Proofs.Items.petLocked_iff`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/item-rules.json`
- Rust implementation: pureCore: `crates/l2-world-data/src/lib.rs::is_stackable`, `crates/l2-world-data/src/lib.rs::is_stackable_strict`, `crates/l2-world-data/src/lib.rs::is_item_stackable`; runtime: `crates/l2-server/src/data_loader.rs::insert_item_row`, `crates/l2-server/src/game_server/kill_rewards.rs::dropped_item_meta`, `crates/l2-server/src/game_server/ground_items.rs::item_wire_props`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Actor/Backpack.js`, `src/GameServer/Bot/BotTradeService.js`, `src/GameServer/Bot/Population/BackgroundDropResolver.js`, `src/GameServer/Item/Item.js`, `src/GameServer/Item/ItemTemplateIndex.js`; symbols `applyResurrection`, `canResurrectTarget`, `consumeSoulshot`, `consumeSpiritshot`, `deleteItem`, `fetchAutoShot`, `fetchAutoSpiritshot`, `fetchConsumable`, `fetchSelectedResurrectionTarget`, `fetchStackable`, `find`, `findRequired`, `findStrict`, `finishCommit`, `indexFor`, `inventoryCapacity`, `packRates`, `prepareCommit`, `progressionForFight`, `rewardDataForSpot`, `rollAdenaForFight`, `rollRewardsForFight`, `rollSpoilForFight`, `shotChargeInfo`, `transferEntries`, `useItem`, `useResurrectionItem`, `useSkillItem`, `validateLine`
- Data audit: item-rules.json flag vectors (explicit true/false/missing; strict (hot and cold resolver) and permissive defaults; non-stackable amount) and 8 data-derived rows cross-checked against real Item.fetchStackable; item-data-invariants.json stackable census (3,763 explicit true / 651 explicit false / 1,670 missing in data/Items + 3 grand-boss).
- Gap status: `partial` - Strict vs permissive stackable defaults, explicit flags and merge keys are modeled and vector-pinned: hot wire, JS Item.fetchStackable, BackgroundDropResolver item snapshots and native is_stackable_strict treat a missing flag as non-stackable; the native permissive ItemTemplate::is_stackable / StaticWorldData::is_item_stackable fallback and the JSON loader flag treat missing/unknown as stackable. Residual gaps: 1,670 data/Items templates and 3 grand-boss templates lack explicit stackable flags (issue 318); the canonical C4 stackable/price/weight audit against public C4 data is still pending (D2-11, issue 359; no confirmed mismatch); 5 duplicate selfIds (5550-5554) remain (issue 318).
- Issue: [#318](https://github.com/TON14/L2Solo/issues/318)
- Cross domains: D8, D1
- Plan: Resolve duplicate selfIds and require/document explicit stackable flags under issue 318; run the canonical D2-11 item/shop numeric audit (issue 359) and add explicit C4 citations for the stackable table; keep strict vs permissive defaults documented and tested.

##### `item.data_bounds` - Item, reward, recipe and shop numeric bounds and structural invariants

- Rule mapping: registry rule `item.data_bounds`
- Area: Item data invariants
- In scope: yes
- Formula: price >= 0 finite; mass >= 0 finite; stackable explicit true/false or missing; recipe level 1..9 && mpCost >= 0 && productCount > 0 && successRate <= 100; reward overall >= 0 finite (overall > 100 allowed) && 0 <= item chance <= 100 && 0 <= min <= max; shop base price >= 0 finite
- Model: No Lean model: numeric/structural data bounds are verified by the read-only d2-baseline census and item-rules.json vectors; loaders clamp/cast fields without a validation layer, so the audit is the control.
- C4 authority: C4 item/reward/recipe numeric ranges and data semantics > pre-cutover JS validators and L2Solo data schemas > committed read-only data-audit baseline
- Semantic owner: l2-server data_loader + l2-items-core recipe parser + read-only D2 data-audit harness; row owner: cov-d2
- Public citations: `l2solo-data-items-tree`, `l2solo-data-recipes-csv`, `l2solo-data-rewards-tree`, `l2solo-data-shop-buy-lists`, `l2solo-js-c4-recipe-items`, `l2solo-js-item-template-index`, `l2solo-js-npc-shop-buy-lists`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/item-rules.json`
- Rust implementation: pureCore: `crates/l2-items-core/src/recipe_items.rs::parse_recipes_csv`; runtime: `crates/l2-server/src/data_loader.rs::insert_item_row`, `crates/l2-server/src/data_loader.rs::parse_reward_groups`, `crates/l2-server/src/data_loader.rs::load_recipes`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Item/ItemTemplateIndex.js`, `src/GameServer/Items/C4RecipeItems.js`, `src/GameServer/World/Generics/NpcShopBuyLists.js`; symbols `RECIPE_DATA_PATH`, `allEntries`, `fetchFallback`, `fetchForNpc`, `find`, `findRequired`, `findStrict`, `indexFor`, `loadRecipeItems`, `nativeSource`, `npcIds`, `resolve`, `resolveByProductId`, `resolveByRecipeId`, `rowForNpc`, `rowsForNpc`
- Data audit: item-rules.json bounds vectors from d2-baseline.json: item price/mass bounds (0 bad, max 48,800,000 / 10,980), stackable flag census, reward bounds (0 bad overall/chance/min/max, 11 overall>100 groups max 200), recipe bounds (0 malformed/invalid rows, level 1..9, mpCost 10..900, productCount 1..650, success rates 25/60/70/100). The baseline SHA-256 manifest pins 195 source files.
- Gap status: `partial` - Current data passes all audited bounds; no loader validation layer rejects future violations, so the baseline drift check is the enforcement. Residual: duplicate selfIds 5550-5554 and 1,670+3 missing stackable flags (issue 318); canonical C4 numeric reconciliation (D2-11, issue 359) pending; reward group overall > 100 is intentionally valid (11 groups).
- Issue: [#318](https://github.com/TON14/L2Solo/issues/318)
- Cross domains: D8
- Plan: Add a read-only loader/data test or checker that fails on new bound violations (reusing the D2 audit harness); resolve duplicate ids and missing flags under issue 318; run the canonical D2-11 item/shop numeric audit (issue 359) and classify any mismatch before changing data.

##### `item.drop_restrictions_and_pet_metadata` - Ground drop restrictions, distance/ownership guards, metadata transfer and spawn instances

- Rule mapping: registry rule `item.drop_restrictions_and_pet_metadata`
- Area: Drops, spoil and Adena rounding
- In scope: yes
- Formula: allowed(actor,item,loc) iff alive && count in 1..owned && (!stackable => count == 1) && dx^2+dy^2 <= 150^2 && |dz| <= 50 && !restricted(selfId) && !blocked(trade/enchant/store/pending) && !petLocked(item); spawn: stackable => 1 instance with amount, non-stackable => amount instances of 1; droppedEnchant = stackable ? 0 : enchant; pet metadata preserved on ground and pickup
- Model: C4Spec/Items.lean exact Boolean model of the restricted selfId set (beginner shots, ambition seal, regalia), Adena exclusion and dropped-enchant rule; item-rules.json pins the full drop eligibility/distance/ownership/blocked-state matrix, spawn instance counts and metadata expectations.
- C4 authority: C4 item drop restrictions and item metadata behavior > pre-cutover L2Solo JS DropItem/Backpack/PickupItem/NpcRewards > native Rust ground-item helper mapping
- Semantic owner: l2-items-core paperdoll restrictions + l2-server ground_items/kill_rewards drop runtime; row owner: cov-d2
- Public citations: `l2solo-data-items-tree`, `l2solo-js-backpack`, `l2solo-js-c4-beginner-shots`, `l2solo-js-castle-services`, `l2solo-js-drop-item`, `l2solo-js-item`, `l2solo-js-npc-rewards`, `l2solo-js-pickup-item`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Items.lean`; status `proven`; theorems `C4Spec.Proofs.Items.isDropRestricted_beginner_shots`, `C4Spec.Proofs.Items.isDropRestricted_seal_and_regalia`, `C4Spec.Proofs.Items.isDropRestricted_known_allowed`, `C4Spec.Proofs.Items.isDropRestricted_iff`, `C4Spec.Proofs.Items.adena_not_drop_restricted`, `C4Spec.Proofs.Items.droppedEnchant_known_values`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/item-rules.json`
- Rust implementation: pureCore: `crates/l2-items-core/src/paperdoll.rs::is_drop_restricted`, `crates/l2-items-core/src/paperdoll.rs::is_castle_regalia`; runtime: `crates/l2-server/src/game_server/ground_items.rs::on_drop_item`, `crates/l2-server/src/game_server/ground_items.rs::execute_pickup_now`, `crates/l2-server/src/game_server/ground_items.rs::spawn_ground_item_and_notify`, `crates/l2-server/src/game_server/kill_rewards.rs::drop_instances`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Actor/Backpack.js`, `src/GameServer/Item/Item.js`, `src/GameServer/Items/C4BeginnerShots.js`, `src/GameServer/Network/Request/DropItem.js`, `src/GameServer/Siege/CastleServices.js`, `src/GameServer/World/Generics/NpcRewards.js`, `src/GameServer/World/Generics/PickupItem.js`; symbols `SOULSHOT`, `SPIRITSHOT`, `applyResurrection`, `awardDrop`, `canResurrectTarget`, `consumeSoulshot`, `consumeSpiritshot`, `deleteItem`, `dropItem`, `fetchAutoShot`, `fetchAutoSpiritshot`, `fetchConsumable`, `fetchSelectedResurrectionTarget`, `fetchStackable`, `isRestricted`, `npcRewards`, `pickup`, `purchaseTaxedShop`, `setTax`, `shopTaxes`, `shotChargeInfo`, `spawnGroundDrop`, `treasury`, `useItem`, `useResurrectionItem`, `useSkillItem`
- Data audit: item-rules.json drop vectors: restricted selfId table (57/1000/3870/5789/5790/6834/6841/6842/6833/6529/7560), 13 drop guard cases (alive/count/owned/non-stackable/range boundaries/restricted/blocked), spawn instance cases for stackable/non-stackable amounts and enchant reset/preserve, derived from data/Items flags; reference behavior cross-checked where pure JS helpers are loadable.
- Gap status: `open` - Native gap (D2-6, issue 337): GroundItem has no pet-metadata field, so a dropped pet item loses its metadata and pickup cannot restore it; on_drop_item has no pet-locked or trade/enchant/store/pending blocked-state guard. Restricted selfId set, distance/count/ownership guards and stackable/non-stackable spawn instance rules match the pre-cutover JS. R-D2-1 geodata scatter landing is tracked under drop.ground_scatter_and_instances. Discovery-ID crosswalk: the discovery rule ID is represented as the two-part alias ["item.drop_restrictions_and_pet", "data"]; it was normalized to item.drop_restrictions_and_pet_metadata because the contiguous discovery token matches the forbidden private-filename scan pattern. No semantic change.
- Issue: [#337](https://github.com/TON14/L2Solo/issues/337)
- Cross domains: D1, D5
- Plan: Add pet metadata to the ground-item and persistence add-item paths and cover drop/pickup round-trip; add the shared pet-locked and blocked-state guards at drop; add deterministic drop guard/restriction/metadata tests matching item-rules.json; cross-link issue 337.

##### `inventory.slot_accounting` - Inventory slot accounting conventions across pickup, warehouse, shop, craft and trade

- Rule mapping: registry rule `inventory.slot_accounting`
- Area: Inventory capacity, weight and slots
- In scope: yes
- Formula: rowSlots(stackable, amount) = stackable ? 1 : amount; bagSlots = sum(rowSlots); pickupAddedSlots(held, stackable, amount) = stackable ? (held ? 0 : 1) : amount; trade raw rows = count(amount > 0 rows); warehouse DB row = 1 slot per row
- Model: C4Spec/Inventory.lean exact integer slot-accounting model and pickup-slot projection; inventory-rules.json pins per-row/bag conventions (stackable, non-stackable legacy amount, equipped rows, duplicate stack rows, zero-amount rows).
- C4 authority: C4 inventory slot capacity and stack-row conventions > pre-cutover L2Solo JS capacity helpers > native Rust row/slot consumers
- Semantic owner: l2-server inventory slot accounting across pickup, warehouse, shop, craft and trade persistence; row owner: cov-d2
- Public citations: `l2solo-js-bot-trade-service`, `l2solo-js-inventory-limits`, `l2solo-js-pickup-capacity`, `l2solo-js-private-store`, `l2solo-js-recipe-crafting`, `l2solo-js-warehouse-item-rules`, `l2solo-rust-economy-verified`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Inventory.lean`; status `proven`; theorems `C4Spec.Proofs.Inventory.rowSlots_stackable`, `C4Spec.Proofs.Inventory.rowSlots_nonstackable`, `C4Spec.Proofs.Inventory.pickupAddedSlots_held_stack`, `C4Spec.Proofs.Inventory.pickupAddedSlots_new_stack`, `C4Spec.Proofs.Inventory.pickupAddedSlots_nonstackable`, `C4Spec.Proofs.Inventory.pickupSlots_held_stack`, `C4Spec.Proofs.Inventory.pickupSlots_nonstackable`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/inventory-rules.json`
- Rust implementation: pureCore: `crates/l2-server/src/game_server/packets.rs::inventory_limit`; runtime: `crates/l2-server/src/persistence.rs::tx_add_item`, `crates/l2-server/src/persistence.rs::tx_inventory_slot_limit`, `crates/l2-server/src/game_server/ground_items.rs::execute_pickup_now`, `crates/l2-server/src/game_server/craft.rs::check_craft_limits`, `crates/l2-server/src/game_server/shop.rs::on_purchase`, `crates/l2-server/src/persistence.rs::settle_player_trade`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Bot/BotTradeService.js`, `src/GameServer/Crafting/RecipeCrafting.js`, `src/GameServer/Inventory/InventoryLimits.js`, `src/GameServer/Inventory/PickupCapacity.js`, `src/GameServer/PrivateStore.js`, `src/GameServer/Warehouse/WarehouseItemRules.js`; symbols `MAX_CAPACITY`, `applyCommittedCraft`, `canDeposit`, `canHumanCraft`, `capacity`, `check`, `checkCraftLimits`, `checkRowCount`, `consumedValid`, `craftSelf`, `finishCommit`, `forActor`, `inventoryCapacity`, `isRestrictedTemplate`, `prepareCommit`, `publishBuy`, `publishSell`, `refusal`, `reserve`, `transferEntries`, `validateLine`
- Data audit: inventory-rules.json slot_accounting vectors: stackable row = 1 slot, non-stackable row = amount, legacy non-stackable amount 3 = 3 slots, mixed bag with equipped row, duplicate stack rows (rows=3, slots=3, distinctSelfIds=2) and zero-amount rows ignored.
- Gap status: `partial` - Normal data conventions agree across paths. Native trade uses raw-row projection with the max(current, limit) give-away allowance (D2-5 fixed, issue 320); craft counts active rows and matches the existing product stack only when enchant == 0 while JS matches by selfId without an enchant filter; warehouse DB checks count one slot per row while native non-stackable legacy rows count amount slots. These legacy/edge conventions remain partial and are pinned by vectors.
- Issue: [#320](https://github.com/TON14/L2Solo/issues/320)
- Plan: Keep the shared slot-accounting table and add path-parity tests for duplicate/replay rows; decide whether craft product-stack matching should key by selfId+enchant or selfId only (residual D2-5 follow-up); document warehouse legacy non-stackable amount slots as a recorded divergence.

##### `inventory.weight_limit_and_penalty` - Carried load, C4 Weight Penalty grades/effects and capacity guards

- Rule mapping: registry rule `inventory.weight_limit_and_penalty`
- Area: Inventory capacity, weight and slots
- In scope: yes
- Formula: load = sum(mass * amount); maxLoad = base(CON,MEN,level) * maxLoadMul + maxLoadAdd; grade = 0 if maxLoad == 0 or load == 0 else 4 if load >= maxLoad else 3 if 5*load >= 4*maxLoad else 2 if 3*load >= 2*maxLoad else 1 if 2*load >= maxLoad else 0; regenPct = [100,50,50,10,10][grade]; wireRunSpdPct = grade < 2 ? 100 : 50; c4RunSpdPct = [100,100,50,50,0][grade]; blocksCombat = grade >= 3; blocksMove = grade >= 4 && !isBot (pre-cutover actor rule; C4Spec/Inventory models the non-bot rule)
- Model: C4Spec/Inventory.lean exact integer threshold/effect model (21 audited Inventory theorems in total); l2-c4-rules-lean already proves weight_penalty_grade_spec, weight_penalty_grade_thresholds, weight_penalty_run_spd_pct_spec, weight_penalty_regen_pct_spec, weight_penalty_blocks_combat_spec and weight_penalty_blocks_move_spec. inventory-rules.json pins 17 load/max-load cases including fractional 66.5/66.7 boundaries and effect tables. The movement block models the non-bot/player rule; the pre-cutover bot exception (no immobile flag for bots at Lv4) is actor-specific and runtime-tested only.
- C4 authority: C4 Weight Penalty (skill 4270) threshold/effect table and C4 carrying-capacity rule; public C4 skill page; pre-cutover JS C4WeightPenalty parity; proven l2-c4-rules-lean helper
- Semantic owner: l2-c4-rules-verified/c4-rules-core weight-penalty rules + l2-server stat_sources and capacity consumers; row owner: cov-d2
- Public citations: `l2hub-c4-skill-4270-weight-penalty`, `l2solo-js-bot-trade-service`, `l2solo-js-inventory-limits`, `l2solo-js-pickup-capacity`, `l2solo-js-recipe-crafting`, `l2solo-js-weight-penalty`, `l2solo-rust-c4-rules-verified`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Inventory.lean`; status `proven`; theorems `C4Spec.Proofs.Inventory.weightPenaltyGrade_zero_max`, `C4Spec.Proofs.Inventory.weightPenaltyGrade_zero_load`, `C4Spec.Proofs.Inventory.weightPenaltyGrade_at_least_four`, `C4Spec.Proofs.Inventory.weightPenaltyGrade_known_values`, `C4Spec.Proofs.Inventory.weightPenaltyGrade_le_four`, `C4Spec.Proofs.Inventory.weightPenaltyRegenPct_known_values`, `C4Spec.Proofs.Inventory.weightPenaltyRegenPct_le_hundred`, `C4Spec.Proofs.Inventory.weightPenaltyWireRunSpdPct_known_values`, `C4Spec.Proofs.Inventory.weightPenaltyBlocks_known_values`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/inventory-rules.json`
- Rust implementation: pureCore: `crates/l2-c4-rules-verified/src/lib.rs::weight_penalty_grade`, `crates/l2-c4-rules-verified/src/lib.rs::weight_penalty_regen_pct`, `crates/l2-c4-rules-verified/src/lib.rs::weight_penalty_blocks_combat`, `crates/l2-c4-rules-verified/src/lib.rs::weight_penalty_blocks_move`, `crates/l2-bot-party-core/src/party_loot_pvp.rs::weight_penalty_grade`; runtime: `crates/l2-server/src/game_server/stat_sources.rs::weight_penalty_grade_for`, `crates/l2-server/src/game_server/stat_sources.rs::apply_weight_penalty`, `crates/l2-server/src/game_server/stat_sources.rs::total_item_load`, `crates/l2-server/src/game_server/ground_items.rs::execute_pickup_now`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Bot/BotTradeService.js`, `src/GameServer/Crafting/RecipeCrafting.js`, `src/GameServer/Inventory/InventoryLimits.js`, `src/GameServer/Inventory/PickupCapacity.js`, `src/GameServer/Items/C4WeightPenalty.js`; symbols `MAX_CAPACITY`, `applyCommittedCraft`, `canHumanCraft`, `capacity`, `check`, `checkCraftLimits`, `consumedValid`, `craftSelf`, `effect`, `finishCommit`, `forActor`, `inventoryCapacity`, `penalty`, `prepareCommit`, `refusal`, `reserve`, `sync`, `transferEntries`, `validateLine`
- Data audit: inventory-rules.json weight vectors: load/maxLoad 0/49/50/66/67/79/80/99/100/150/1000, zero max loads, fractional 66.5/66.7 boundaries, and expected grade, regenPct, wireRunSpdPct, c4RunSpdPct, blocksCombat, blocksMove; picks cross-checked against C4Lean threshold semantics.
- Gap status: `open` - Wiring gap (D2-7, issue 340): stat_sources.rs::weight_penalty_grade_for calls the duplicate f64 l2-bot-party-core helper instead of the proven integer l2_c4_rules_verified::weight_penalty_grade; regen and combat/movement block helpers do come from the verified core. The duplicate is an unproven implementation (integer fast path agrees; fractional behavior is tested-only). C4WeightPenalty Lv2-4 wire run-speed 0.5 vs C4 run_spd_pct(4)=0 is documented as wire-stat vs immobility distinction; the pre-cutover C4WeightPenalty.effect bot exception (immobile only for !isBot at Lv4; bots keep runSpdMul 0.5/mute) is omitted from the C4Spec blocksMove model and documented here as actor-specific/runtime-tested. Trade overweight give-away parity is fixed under trade.capacity_guards (issue 320).
- Issue: [#340](https://github.com/TON14/L2Solo/issues/340)
- Cross domains: D3
- Plan: Replace the duplicate runtime weight grade with the verified integer core plus an explicit f64 rounding wrapper, or prove/refine the duplicate helper and add integer+fractional equivalence tests; keep the Lv4 wire-stat vs movement-block distinction documented; update COVERAGE wiring claims (issue 340).

##### `inventory.pickup_capacity` - Pickup capacity refusal and claim-before-award conservation edge

- Rule mapping: registry rule `inventory.pickup_capacity`
- Area: Inventory capacity, weight and slots
- In scope: yes
- Formula: addedSlots = stackable ? (held ? 0 : 1) : amount; slotsRefused = slots + addedSlots > limit; weightRefused = mass > 0 && isFinite(maxLoad) && load + mass*amount > maxLoad; reason = slotsRefused ? "slots" (129) : weightRefused ? "weight" (422) : null
- Model: C4Spec/Inventory.lean exact integer/rational pickup refusal (slots first, weight second, weightless-overload exception) with 21 audited Inventory theorems; invalid-amount and finite-maxLoad checks are runtime-only and not modeled (native returns slots for amount <= 0; JS check validates amount separately; the refusal helper has no amount guard). inventory-rules.json has 13 pickup vectors cross-checked against the real pre-cutover PickupCapacity.refusal.
- C4 authority: C4 pickup capacity rule and slot/weight refusal > pre-cutover L2Solo JS PickupCapacity/InventoryLimits > native l2-items-core pickup_capacity_refusal
- Semantic owner: l2-items-core pickup_capacity_refusal + l2-server ground_items pickup runtime; row owner: cov-d2
- Public citations: `l2solo-js-inventory-limits`, `l2solo-js-personal-warehouse`, `l2solo-js-pickup-capacity`, `l2solo-js-pickup-item`, `l2solo-js-weight-penalty`, `l2solo-rust-economy-verified`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Inventory.lean`; status `proven`; theorems `C4Spec.Proofs.Inventory.pickupRefusal_full_bag_new_stack`, `C4Spec.Proofs.Inventory.pickupRefusal_held_stack_weightless`, `C4Spec.Proofs.Inventory.pickupRefusal_weight`, `C4Spec.Proofs.Inventory.pickupRefusal_weightless_allowed`, `C4Spec.Proofs.Inventory.pickupRefusal_slots_before_weight`, `C4Spec.Proofs.Inventory.pickupSlots_held_stack`, `C4Spec.Proofs.Inventory.pickupSlots_nonstackable`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/inventory-rules.json`
- Rust implementation: pureCore: `crates/l2-items-core/src/paperdoll.rs::pickup_capacity_refusal`; runtime: `crates/l2-server/src/game_server/ground_items.rs::execute_pickup_now`, `crates/l2-server/src/game_server/ground_items.rs::on_pickup_request`, `crates/l2-server/src/game_server/ground_items.rs::tick_ground_pickups`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Inventory/InventoryLimits.js`, `src/GameServer/Inventory/PickupCapacity.js`, `src/GameServer/Items/C4WeightPenalty.js`, `src/GameServer/Warehouse/PersonalWarehouse.js`, `src/GameServer/World/Generics/PickupItem.js`; symbols `MAX_CAPACITY`, `capacity`, `check`, `effect`, `forActor`, `hasBlockedState`, `isWarehouseNpc`, `penalty`, `pickup`, `playerTransfer`, `refusal`, `reserve`, `sync`, `validateLines`
- Data audit: inventory-rules.json pickup vectors: normal new stack, held-stack no-slot, non-stackable amount, full-bag new/held stack, weight refusal, weightless overload allowed, heavy overload refused, NaN/Infinity max-load skip, both-fail slots priority and held-irrelevant non-stackable; cross-checked against real PickupCapacity.refusal.
- Gap status: `open` - Normal refusal behavior matches JS (slots/weight, weightless exception, held stack by selfId, console 129/422) and vectors are cross-checked; JS in-flight reservations are unnecessary for synchronous native pickup; the invalid-amount guard (native returns slots for amount <= 0) and finite-maxLoad check are runtime-only and not modeled/covered by the refusal vectors. Remaining conservation edge (D2-8, issue 338): execute_pickup_now claims/deletes the ground item before add_item; the refusal does not precheck stack overflow at MAX_STACK, so a pickup into a full stack or an add_item failure can lose the item.
- Issue: [#338](https://github.com/TON14/L2Solo/issues/338)
- Plan: Add a stack-overflow precheck to the pickup refusal or restore the ground item on award failure; add a deterministic MAX_STACK pickup conservation test and an add_item failure/restore test; cross-link issue 338 and the spoil land_sweep conservation policy.

##### `drop.ground_scatter_and_instances` - Ground drop instance split, scatter geometry and reward-roll guards

- Rule mapping: registry rule `drop.ground_scatter_and_instances`
- Area: Drops, spoil and Adena rounding
- In scope: yes
- Formula: instances = stackable ? 1 : amount; instanceAmount = stackable ? amount : 1; native scatter: angle = rng1 * TAU, radius = sqrt(rng2) * 50, dx = round(cos(angle)*radius), dy = round(sin(angle)*radius); JS scatter: radius = sqrt(rng1) * 50, angle = rng2 * TAU; rollsRewards = attackable && !alreadyRolled
- Model: No Lean model: f64 trigonometry/RNG scatter geometry and integer instance counts are pinned by drop-instances.json vectors and runtime tests; geodata landing and RNG draw order are recorded divergences, not modeled.
- C4 authority: C4 ground-drop scatter and stack/non-stack instance rules > pre-cutover L2Solo JS NpcRewards/SpeckMath > native kill_rewards/ground_items mapping
- Semantic owner: l2-server kill_rewards reward-to-ground spawn path + ground_items world; row owner: cov-d2
- Public citations: `l2solo-js-npc-died`, `l2solo-js-npc-rewards`, `l2solo-js-speck-math`, `l2solo-js-spoil-sweep`, `l2solo-rust-cold-world-core-rewards`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/drop-instances.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/kill_rewards.rs::scatter_point`, `crates/l2-server/src/game_server/kill_rewards.rs::drop_instances`, `crates/l2-server/src/game_server/kill_rewards.rs::on_npc_killed`, `crates/l2-server/src/game_server/ground_items.rs::spawn_ground_item_and_notify`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Actor/Generics/NpcDied.js`, `src/GameServer/Npc/SpoilSweep.js`, `src/GameServer/SpeckMath.js`, `src/GameServer/World/Generics/NpcRewards.js`; symbols `Circle`, `awardDrop`, `fetchSpoilGroups`, `hasSpoils`, `npcDied`, `npcRewards`, `partyRewardShares`, `rewardParticipants`, `rollSpoils`, `spawnGroundDrop`, `validPartyMembers`
- Data audit: drop-instances.json: 5 stackable/non-stackable instance vectors (amounts 1/3/50/1000), 6 scatter geometry vectors for native angle-then-radius and JS radius-then-angle draw orders (radius bound <= 50.75 after integer rounding), RNG draw-order/geodata-landing audit, and 3 reward-roll guard vectors (attackable fresh/second-hit/non-attackable).
- Gap status: `closed` - Stackable/non-stackable instance split and 50-radius scatter bounds match the pre-cutover JS. Recorded reference divergences: R-D2-1 native skips the JS geodata straightMoveEnd landing (a drop can land inside an obstacle/water tile), and the native draw order is angle-then-radius while JS draws radius-then-angle (identical distribution, different deterministic seed replay). Attackable/fresh-corpse guards match; land_sweep full-bag/award-failure conservation is tracked with spoil.chance_and_amount and issue 338.
- Issue: none
- Cross domains: D1
- Plan: Keep R-D2-1 and the RNG draw-order difference as recorded divergences (or align draw order if seed-replay parity becomes required); add deterministic RNG-sequence tests when the draw order is decided; retain the bounded ground-world eviction policy documented as memory-safety rather than C4.

##### `shop.price_resolution` - NPC shop buy-list price resolution (rate=1, rounding, fallback and clamp)

- Rule mapping: registry rule `shop.price_resolution`
- Area: Shops, prices and tax
- In scope: yes
- Formula: base = entryBasePrice ?? itemPrice; resolved = max(0, Number(base) || 0); price = resolved == 0 ? 0 : max(1, round(resolved * 1)); multiplier = 1 for every preset; nativeClamped = min(price, 2^31-1)
- Model: C4Spec/Economy.lean exact integer model of the rate=1 canonical price; shop-rules.json has 15 price vectors covering 0, negative, fractional half-up values (0.4/1.4/1.5/2.5/3.5/10.5/163202.5), non-finite fallback, i32 boundary and native clamp, plus 3 entry-fallback vectors; price vectors cross-checked against real NpcShopPriceScale.price.
- C4 authority: C4 NPC shop price semantics (prices x1; rates never scale shop prices) and embedded buy-list prices > pre-cutover JS NpcShopPriceScale/NpcShopBuyLists > native shop price mapping
- Semantic owner: l2-server shop.rs price resolution + data_loader item price + embedded buy-list data; row owner: cov-d2
- Public citations: `l2solo-data-shop-buy-lists`, `l2solo-js-buy-shop`, `l2solo-js-npc-shop-buy-lists`, `l2solo-js-npc-shop-price-scale`, `l2solo-rust-data-loader`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Economy.lean`; status `proven`; theorems `C4Spec.Proofs.Economy.shopPriceFromNat_zero`, `C4Spec.Proofs.Economy.shopPriceFromNat_positive`, `C4Spec.Proofs.Economy.shopPriceFromNat_ge_one`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/shop-rules.json`
- Rust implementation: pureCore: `crates/l2-server/src/game_server/shop.rs::scale_npc_price`; runtime: `crates/l2-server/src/game_server/shop.rs::handle_bypass_buy_shop`, `crates/l2-server/src/game_server/shop.rs::on_purchase`, `crates/l2-server/src/data_loader.rs::insert_item_row`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/World/Generics/NpcBypasses/BuyShop.js`, `src/GameServer/World/Generics/NpcShopBuyLists.js`, `src/GameServer/World/Generics/NpcShopPriceScale.js`; symbols `activeNpcShop`, `allEntries`, `castleTax`, `fetchFallback`, `fetchForNpc`, `multiplier`, `npcIds`, `price`, `purchaseList`, `rowForNpc`, `rowsForNpc`
- Data audit: shop-rules.json price vectors cross-checked against real NpcShopPriceScale.price/multiplier; the embedded buy-list closure (87 lists/100 NPCs/3,832 entries, 0 missing templates, 0 bad base prices) and max base price 12,000,000 are audited in d2-baseline/item-data-invariants; canonical C4 merchant buy-list reconciliation (D2-11) is still pending.
- Gap status: `partial` - Price formula matches pre-cutover JS for finite base prices including Math.round half-up; native clamps to i32::MAX where JS has no explicit clamp, and skips unknown item templates (none in current data). Residual: embedded buy-list provenance is not documented in the repo and a secondary source comparison suggested broad list/price differences, not yet reconciled against canonical public C4 data (D2-11, issue 359); no confirmed numeric bug for current data. Castle tax on purchases is covered by shop.castle_tax (issue 317).
- Issue: [#359](https://github.com/TON14/L2Solo/issues/359)
- Cross domains: D4
- Plan: Run the canonical C4 merchant buy-list and item price audit (D2-11, issue 359) with public citations and classify any discrepancy before changing data; document the embedded buy-list generator/provenance; add a rounding/fallback/unknown-item runtime test; keep i32 clamp documented.

##### `shop.buy_guards` - NPC purchase admission guards (list, amounts, price, overflow, stack, slots/weight, Adena, atomicity)

- Rule mapping: registry rule `shop.buy_guards`
- Area: Shops, prices and tax
- In scope: yes
- Formula: allowed iff listId == activeListId && non-empty even item batch && known items && amount >= 1 && unitPrice >= (isAdmin ? 0 : 1) && unitPrice <= i32::MAX && lineCost = amount*unitPrice <= i32::MAX && total = sum(lineCost) <= i32::MAX && stackCurrent + stackAdded <= i32::MAX && slots/weight fit && (isAdmin || (hasAdena && adena >= total)); charge = isAdmin ? 0 : total
- Model: C4Spec/Economy.lean exact integer purchase-cost/admission model (line costs, basket total, i32 caps, Adena coverage, admin bypass, stack cap); shop-rules.json pins line/basket/price-mismatch/unknown-item/insufficient-Adena/admin/list-id/stack-cap cases.
- C4 authority: C4 NPC purchase guards and capacity/stack/price rules > pre-cutover JS Purchase/BuyShop parity > native shop.rs on_purchase
- Semantic owner: l2-server shop.rs on_purchase + persistence purchase_from_npc transaction; row owner: cov-d2
- Public citations: `l2solo-js-buy-shop`, `l2solo-js-inventory-limits`, `l2solo-js-npc-shop-buy-lists`, `l2solo-js-npc-shop-price-scale`, `l2solo-js-purchase`, `l2solo-js-weight-penalty`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Economy.lean`; status `proven`; theorems `C4Spec.Proofs.Economy.lineAllowed_cases`, `C4Spec.Proofs.Economy.lineCost_le_cap`, `C4Spec.Proofs.Economy.lineCost_positive`, `C4Spec.Proofs.Economy.basketTotal_known_values`, `C4Spec.Proofs.Economy.buyTotalFits_iff`, `C4Spec.Proofs.Economy.adenaCovers_iff`, `C4Spec.Proofs.Economy.chargeFor_admin`, `C4Spec.Proofs.Economy.chargeFor_normal`, `C4Spec.Proofs.Economy.buyAdmitted_admin`, `C4Spec.Proofs.Economy.buyAdmitted_normal_iff`, `C4Spec.Proofs.Economy.stackWithinCap_known_values`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/shop-rules.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/shop.rs::on_purchase`, `crates/l2-server/src/game_server/shop.rs::handle_bypass_buy_shop`, `crates/l2-server/src/game_server/shop.rs::is_nearby_npc_talk`, `crates/l2-server/src/persistence.rs::purchase_from_npc`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Inventory/InventoryLimits.js`, `src/GameServer/Items/C4WeightPenalty.js`, `src/GameServer/Network/Request/Purchase.js`, `src/GameServer/World/Generics/NpcBypasses/BuyShop.js`, `src/GameServer/World/Generics/NpcShopBuyLists.js`, `src/GameServer/World/Generics/NpcShopPriceScale.js`; symbols `MAX_CAPACITY`, `activeNpcShop`, `allEntries`, `capacity`, `castleTax`, `consume`, `effect`, `fetchFallback`, `fetchForNpc`, `forActor`, `multiplier`, `npcIds`, `penalty`, `price`, `purchase`, `purchaseList`, `rowForNpc`, `rowsForNpc`, `sync`
- Data audit: shop-rules.json buy_guards vectors: 14 admission cases (normal, amount 0, unit price 0 normal/admin, unknown item, price mismatch, negative price, line overflow 2*2e9, total overflow, empty batch, list id match/mismatch, adena boundary) and 3 stack-cap cases; reference admission model from the pre-cutover Purchase guards.
- Gap status: `partial` - Native matches JS for ordinary buy guards and atomic rollback; castle tax quote validation/taxed charging is implemented under shop.castle_tax (issue 317) with residual setTax/treasury-spend UI and ownership persistence. Residual: admin/free shop semantics are only partially audited (is_admin set false in the bypass path); purchase line decode limits depend on the protocol layer (native sell-line cap 250 vs JS 148); stack/slot held-row counting vs enchant/pet merge key has legacy edges (issue 337); canonical shop data audit D2-11 pending.
- Issue: [#317](https://github.com/TON14/L2Solo/issues/317)
- Cross domains: D4
- Plan: Audit the admin/free shop path and reconcile batch line caps with the JS 148 limit; add rollback/failure-message tests for each guard; tie quote-change behavior to shop.castle_tax/issue 317; keep stack/slot legacy edge notes aligned with inventory.slot_accounting; run the D2-11 canonical shop data audit.

##### `warehouse.item_eligibility` - Warehouse deposit/withdraw item eligibility, blocked states and NPC/window guards

- Rule mapping: registry rule `warehouse.item_eligibility`
- Area: Warehouse and fees
- In scope: yes
- Formula: canDeposit(item) = amount > 0 && !equipped && !petLocked && !regalia(selfId) && class2 != 3 && kind != Other.Quest; canWithdraw(row, req) = ownedByAccount && !petLocked && (stackable ? 1 <= req <= rowAmount : req == 1); blocked = dead || leaving || privateStore || activeEnchant || activeTrade; npcAllowed = living && windowOpen && title in {Warehouse Keeper/Chief/Freightman} && distance <= 300 && !arenaManager
- Model: No dedicated Lean model: warehouse item eligibility is a Boolean guard table pinned by warehouse-eligibility.json; deposit vectors are cross-checked against real WarehouseItemRules.canDeposit. Capacity arithmetic is modeled separately in warehouse.capacity.
- C4 authority: C4 warehouse mechanics and item eligibility > pre-cutover JS WarehouseItemRules/PersonalWarehouse parity > native warehouse.rs guards
- Semantic owner: l2-server warehouse.rs guards + persistence warehouse batches; row owner: cov-d2
- Public citations: `l2solo-js-c4-beginner-shots`, `l2solo-js-castle-services`, `l2solo-js-item`, `l2solo-js-personal-warehouse`, `l2solo-js-personal-warehouse-limits`, `l2solo-js-warehouse-item-rules`, `l2solo-rust-data-loader`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/warehouse-eligibility.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/warehouse.rs::can_deposit_item`, `crates/l2-server/src/game_server/warehouse.rs::is_warehouse_npc`, `crates/l2-server/src/game_server/warehouse.rs::on_warehouse_deposit`, `crates/l2-server/src/game_server/warehouse.rs::on_warehouse_withdraw`, `crates/l2-server/src/persistence.rs::warehouse_deposit_batch`, `crates/l2-server/src/persistence.rs::warehouse_withdraw_batch`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Item/Item.js`, `src/GameServer/Items/C4BeginnerShots.js`, `src/GameServer/Siege/CastleServices.js`, `src/GameServer/Warehouse/PersonalWarehouse.js`, `src/GameServer/Warehouse/PersonalWarehouseLimits.js`, `src/GameServer/Warehouse/WarehouseItemRules.js`; symbols `SOULSHOT`, `SPIRITSHOT`, `canDeposit`, `clanCapacity`, `fetchConsumable`, `fetchStackable`, `forActor`, `hasBlockedState`, `isPlayer`, `isRestricted`, `isWarehouseNpc`, `playerCapacity`, `playerTransfer`, `purchaseTaxedShop`, `setTax`, `shopTaxes`, `treasury`, `validateLines`
- Data audit: warehouse-eligibility.json: 9 deposit cases (normal, equipped, pet-locked, regalia, quest, class2 3, Adena, zero amount, beginner shot) cross-checked against real WarehouseItemRules.canDeposit; 7 withdraw cases (stackable partial/full/over, non-stackable, pet-locked, wrong account); 6 blocked-state cases; 8 NPC/title/radius/arena cases.
- Gap status: `partial` - Normal deposit/withdraw eligibility matches pre-cutover JS for non-pet items; native gaps: can_deposit_item omits the pet-locked check, is_warehouse_npc blocks private store and enchant but not an active trade, and there is no native clan/castle warehouse runtime (issue 339). Native adds the Arena Manager 8225 exclusion and case-insensitive title matching; deposit target SQL requires amount > 0 while JS does not (zero-row edge). Pet-locked/guard work is issue 337.
- Issue: [#337](https://github.com/TON14/L2Solo/issues/337)
- Cross domains: D4
- Plan: Apply the shared pet-locked predicate at deposit/withdraw and block active trade in warehouse state checks (issue 337); add eligibility-table/NPC tests matching warehouse-eligibility.json; track clan/castle warehouse as a separate feature decision (issue 339); cross-link capacity/ExStorage in warehouse.capacity.

##### `trade.item_eligibility` - Trade offer eligibility, restrictions and line/count policy

- Rule mapping: registry rule `trade.item_eligibility`
- Area: Trade escrow, settlement and conservation
- In scope: yes
- Formula: tradable(item) = amount > 0 && !equipped && selfId not in {5789,5790,3870} && selfId not in 6834..6841 && class2 != 3 && kind not in {Other.Quest, Other.PetCollar} && !petLocked && !quest && !reserved; offerAllowed = tradable && amount in 1..owned && (stackable || amount == 1) && !duplicateObjectId && lines < lineLimit; native lineLimit = 64, JS bot-trade lineLimit = 8, MIN_ADENA_RETAIN = 1000, MAX_ITEM_AMOUNT = 10000
- Model: No dedicated Lean model: trade offer eligibility/policy is a Boolean/integer guard table pinned by trade-settlement.json; settlement conservation itself is modeled in C4Spec/Trade.lean under trade.settlement_conservation.
- C4 authority: C4 TradeList offer restrictions and duplicate-object semantics + L2Solo bot-trade policy parity > native trade.rs and persistence validation
- Semantic owner: l2-server trade.rs offer validation + persistence settle_player_trade revalidation; row owner: cov-d2
- Public citations: `l2solo-js-add-trade-item`, `l2solo-js-bot-trade-service`, `l2solo-js-c4-beginner-shots`, `l2solo-js-castle-services`, `l2solo-js-item`, `l2solo-js-private-store`, `l2solo-js-trade-done`, `l2solo-js-trade-request`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/trade-settlement.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/trade.rs::is_tradeable_item`, `crates/l2-server/src/game_server/trade.rs::is_stackable_item`, `crates/l2-server/src/game_server/trade.rs::on_add_trade_item`, `crates/l2-server/src/persistence.rs::settle_player_trade`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Bot/BotTradeService.js`, `src/GameServer/Item/Item.js`, `src/GameServer/Items/C4BeginnerShots.js`, `src/GameServer/Network/Request/AddTradeItem.js`, `src/GameServer/Network/Request/TradeDone.js`, `src/GameServer/Network/Request/TradeRequest.js`, `src/GameServer/PrivateStore.js`, `src/GameServer/Siege/CastleServices.js`; symbols `SOULSHOT`, `SPIRITSHOT`, `addTradeItem`, `checkRowCount`, `fetchConsumable`, `fetchStackable`, `finishCommit`, `inventoryCapacity`, `isRestricted`, `isRestrictedTemplate`, `prepareCommit`, `publishBuy`, `publishSell`, `purchaseTaxedShop`, `setTax`, `shopTaxes`, `tradeDone`, `tradeRequest`, `transferEntries`, `treasury`, `validateLine`
- Data audit: trade-settlement.json eligibility vectors: 14 item eligibility cases (normal potion, Adena, weapon, equipped, beginner shots, ambition seal, regalia 6834/6841, non-regalia 6842, quest kind, pet collar, pet-locked, class2 3, zero amount) and 6 offer cases (stackable count/over-owned, non-stackable 1/2, duplicate objectId, line limit 64); reference behavior transcribed from the pre-cutover/native guards.
- Gap status: `partial` - Native player trade follows C4 duplicate-object rejection and blocks Other.PetCollar/class2 3/ambition seal; it does not check pet-locked or model quest/reserved flags (issue 337). Bot-vs-player policy deltas (D2-12): pre-cutover bot trade enforces retain 1000, item amount cap 10000 and 8 lines; native allows full stacks and 64 lines. Player-to-bot trade scope is issue 291. Item metadata/enchant key handling is covered by settlement vectors.
- Issue: [#337](https://github.com/TON14/L2Solo/issues/337)
- Cross domains: D5
- Plan: Add the shared pet-locked predicate to is_tradeable_item and revalidation (issue 337); record the bot-vs-player retain/cap/line policy decision in the registry and implement either player alignment or an explicit bot-only policy (D2-12); add offer eligibility/duplicate/line-limit tests matching trade-settlement.json; keep player-to-bot trade scope in issue 291.

##### `trade.escrow_lifecycle` - Player trade escrow lifecycle and confirmation state machine

- Rule mapping: registry rule `trade.escrow_lifecycle`
- Area: Trade escrow, settlement and conservation
- In scope: yes
- Formula: states: idle -> requested (request) -> open (accept) -> settled (both confirm); any non-terminal state + decline/expire/cancel/partnerGone/partnerDead/partnerStore/outOfRange -> cancelled; settled and cancelled are terminal; confirm from an already-confirmed side is a no-op; confirm when the other side is already confirmed settles; add is only allowed while open and neither side confirmed
- Model: C4Spec/Trade.lean exact escrow confirmation model (readyToSettle iff both confirmed; idempotent confirmA/confirmB; cancel resets; settleIfReady gate); trade-settlement.json has 17 transition vectors (request/accept/decline/expire/confirm first/both/idempotent/settled terminal/cancel/partner gone/dead/store/out-of-range/add-while-confirmed/cancelled terminal).
- C4 authority: C4 trade request/answer/add/confirm opcode semantics and TradeList/TradeDone behavior > pre-cutover JS trade handlers and BotTradeService parity > native trade.rs state machine
- Semantic owner: l2-server trade.rs pending/active trade state machine + persistence settlement; row owner: cov-d2
- Public citations: `l2solo-js-add-trade-item`, `l2solo-js-bot-trade-service`, `l2solo-js-trade-done`, `l2solo-js-trade-request`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Trade.lean`; status `proven`; theorems `C4Spec.Proofs.Trade.readyToSettle_iff`, `C4Spec.Proofs.Trade.confirmA_idempotent`, `C4Spec.Proofs.Trade.confirmB_idempotent`, `C4Spec.Proofs.Trade.confirmA_then_B_ready`, `C4Spec.Proofs.Trade.cancelEscrow_not_ready`, `C4Spec.Proofs.Trade.settleIfReady_none_not_ready`, `C4Spec.Proofs.Trade.settleIfReady_some_ready`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/trade-settlement.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/trade.rs::on_trade_request`, `crates/l2-server/src/game_server/trade.rs::on_answer_trade_request`, `crates/l2-server/src/game_server/trade.rs::on_add_trade_item`, `crates/l2-server/src/game_server/trade.rs::on_trade_done`, `crates/l2-server/src/game_server/trade.rs::tick_trades`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Bot/BotTradeService.js`, `src/GameServer/Network/Request/AddTradeItem.js`, `src/GameServer/Network/Request/TradeDone.js`, `src/GameServer/Network/Request/TradeRequest.js`; symbols `addTradeItem`, `finishCommit`, `inventoryCapacity`, `prepareCommit`, `tradeDone`, `tradeRequest`, `transferEntries`, `validateLine`
- Data audit: trade-settlement.json escrow vectors: 17 state-machine transitions covering request/accept/decline/expire, first/second confirmation, idempotent confirmation, terminal settled/cancelled, cancel while confirmed, partner gone/dead/private-store/out-of-range and add-while-confirmed no-op; reference state machine transcribed from native trade.rs and pre-cutover JS handlers.
- Gap status: `partial` - Native implements a general player-player trade richer than the pre-cutover JS bot-only trade: request TTL 15s, MAX_TRADE_LINES=64, duplicate objectId rejection, confirmation idempotency, partner/range/death/store cancellation and atomic settlement. Residual policy (D2-12, issue 360): native allows empty swaps while pre-cutover bot trade rejects empty trades; bot retain/amount/line limits differ (trade.item_eligibility); player-to-bot trade is issue 291; dedicated trade.rs unit/state-machine tests were absent and are now represented by oracle vectors.
- Issue: [#360](https://github.com/TON14/L2Solo/issues/360)
- Cross domains: D5
- Plan: Record the empty-trade policy decision (allow vs reject) and align tests/registry (D2-12, issue 360); add state-machine tests for timeout/cancel/duplicate/line-limit/partner-state/confirm-idempotency if not already covered; keep packet ordering in golden/live tests; cross-link queue telemetry issue 291.

##### `trade.settlement_conservation` - Player trade settlement conservation and atomicity

- Rule mapping: registry rule `trade.settlement_conservation`
- Area: Trade escrow, settlement and conservation
- In scope: yes
- Formula: sets A,B (item key = selfId:enchant -> count); offers offerA, offerB; require offerA <= A and offerB <= B; A_after = A - offerA + offerB; B_after = B - offerB + offerA; conserved: for all keys A_after + B_after == A + B; A_after <= MAX_STACK and B_after <= MAX_STACK; Adena (selfId 57) is an ordinary offered stack, so adena total is conserved with no fee
- Model: C4Spec/Trade.lean conservation model over item-count vectors (selfId:enchant), offers held preconditions, simultaneous swap, Adena conservation and MAX_STACK delivery cap; trade-settlement.json has 8 settlement scenarios (single swap, same-item stacks, empty swap, Adena swap, enchant-keyed stacks, missing offer, stack overflow, double swap) with before/after totals and conservation flags.
- C4 authority: C4 trade settlement conservation and no-fee/no-creation semantics > pre-cutover JS BotTradeService commit parity > native settlement transaction and proven economy split/merge primitives
- Semantic owner: l2-server persistence settle_player_trade IMMEDIATE transaction + l2-items-core trade capacity projection; row owner: cov-d2
- Public citations: `l2solo-js-bot-trade-service`, `l2solo-js-economy-native`, `l2solo-js-trade-done`, `l2solo-rust-economy-verified`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Trade.lean`; status `proven`; theorems `C4Spec.Proofs.Trade.settle_total_conserved`, `C4Spec.Proofs.Trade.settle_adena_conserved`, `C4Spec.Proofs.Trade.settle_empty_identity`, `C4Spec.Proofs.Trade.settle_no_item_creation`, `C4Spec.Proofs.Trade.settle_stack_cap`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/trade-settlement.json`
- Rust implementation: pureCore: `crates/l2-items-core/src/trade_capacity.rs::project_trade_receiver_capacity`, `crates/l2-economy-verified/src/lib.rs::split_stack`, `crates/l2-economy-verified/src/lib.rs::merge_stacks`; runtime: `crates/l2-server/src/persistence.rs::settle_player_trade`, `crates/l2-server/src/game_server/trade.rs::on_trade_done`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Bot/BotTradeService.js`, `src/GameServer/EconomyNative.js`, `src/GameServer/Network/Request/TradeDone.js`; symbols `MAX_ADENA`, `MAX_STACK`, `WAREHOUSE_DEPOSIT_FEE_PER_SLOT`, `finishCommit`, `inventoryCapacity`, `mergeStacks`, `prepareCommit`, `splitStack`, `tradeDone`, `transferAdena`, `transferEntries`, `validateLine`, `warehouseDeposit`, `warehouseDepositFee`, `warehouseWithdraw`
- Data audit: trade-settlement.json settlement vectors: 8 scenarios with per-key before/after maps, conservation=true, adenaConserved=true (except rejected cases), stack-overflow rejection, offer-missing rejection, enchant-keyed stacks, empty-swap identity and double swap; reference model implements the simultaneous swap conservation formula in C4Spec/Trade.lean.
- Gap status: `partial` - No player-trade conservation bug found: both offers are removed before either delivery in one IMMEDIATE transaction, revalidation runs inside the transaction, stack merges respect MAX_STACK and rollback is tested. Differences from pre-cutover bot trade are policy/representation (empty swap allowed, native inserts delivered non-stackable rows at slot 0, bot retain/reservation policy) and are recorded under trade.escrow_lifecycle/trade.item_eligibility and D2-12 (issue 360); the SQL transaction and SELECT-target selection are runtime-tested, not Aeneas-refined. The AFK bot market (#308) is a different path and out of player-trade scope.
- Issue: [#360](https://github.com/TON14/L2Solo/issues/360)
- Plan: Keep the conservation model/vectors; add randomized property/settlement tests against the abstract model if desired; decide empty-trade and metadata-slot policy (D2-12, issue 360); keep #308 bot-market conservation separate; no runtime fix required for player trade.

##### `craft.craft_level_and_learning` - Craft level resolution, automatic common craft level and recipe learning

- Rule mapping: registry rule `craft.craft_level_and_learning`
- Area: Crafting and recipes
- In scope: yes
- Formula: autoCommonCraftLevel(level) = count(req in [5,20,28,36,43,49,55,62,70] : req <= level); automaticCommonSkills(level) = [{1322,1}] + (auto > 0 ? [{1320,auto}] : []); dwarvenCraftLevel = learnedSkill172 ?? (isCrafter ? 1 : 0); commonCraftLevel = learnedSkill1320 ?? autoCommonCraftLevel(characterLevel); useRecipeItem: learnable = !known && craftLevel >= recipeLevel; consumed = learned = learnable; scrollAfter = scrollCount - (learnable ? 1 : 0)
- Model: C4Spec/Craft.lean exact integer model of auto common level (bounded 0..9), automatic skills, dwarven/common craft-level fallback and scroll consumption; craft.json pins 22 character-level auto cases (cross-checked against real CommonCraftSkills.levelForCharacter/automaticSkills), 5 craft-level fallback cases and 4 recipe-learning cases.
- C4 authority: C4 Create Item/Create Common Item skills and recipe learning semantics; public C4 skill pages; pre-cutover JS CommonCraftSkills and Backpack parity
- Semantic owner: l2-server enter_world automatic skill reconcile + craft.rs learning/recipe book handlers; row owner: cov-d2
- Public citations: `l2hub-c4-skill-1320-create-common-item`, `l2hub-c4-skill-1322-create-common-item`, `l2hub-c4-skill-172-create-item`, `l2solo-js-backpack`, `l2solo-js-c4-recipe-items`, `l2solo-js-common-craft-skills`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Craft.lean`; status `proven`; theorems `C4Spec.Proofs.Craft.autoCommonCraftLevel_known_values`, `C4Spec.Proofs.Craft.autoCommonCraftLevel_le_nine`, `C4Spec.Proofs.Craft.automaticCommonSkills_known_values`, `C4Spec.Proofs.Craft.dwarvenCraftLevel_known_values`, `C4Spec.Proofs.Craft.commonCraftLevel_known_values`, `C4Spec.Proofs.Craft.canLearnRecipe_known_values`, `C4Spec.Proofs.Craft.useRecipeItem_known_values`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/craft.json`
- Rust implementation: pureCore: `crates/l2-server/src/game_server/enter_world.rs::common_craft_level`; runtime: `crates/l2-server/src/game_server/enter_world.rs::reconcile_automatic_skills`, `crates/l2-server/src/game_server/craft.rs::craft_level_for`, `crates/l2-server/src/game_server/craft.rs::on_use_recipe_item`, `crates/l2-server/src/game_server/craft.rs::on_recipe_book_open`, `crates/l2-server/src/persistence.rs::register_recipe_from_item`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Actor/Backpack.js`, `src/GameServer/Crafting/CommonCraftSkills.js`, `src/GameServer/Items/C4RecipeItems.js`; symbols `RECIPE_DATA_PATH`, `REQUIRED_LEVELS`, `applyResurrection`, `automaticSkills`, `canResurrectTarget`, `consumeSoulshot`, `consumeSpiritshot`, `deleteItem`, `fetchAutoShot`, `fetchAutoSpiritshot`, `fetchSelectedResurrectionTarget`, `levelForCharacter`, `loadRecipeItems`, `nativeSource`, `resolve`, `resolveByProductId`, `resolveByRecipeId`, `shotChargeInfo`, `useItem`, `useResurrectionItem`, `useSkillItem`
- Data audit: craft.json level/learning vectors: auto common level at 0..80 with all threshold boundaries (4/5, 19/20, ..., 69/70), 78 and 80; automatic skills for levels 4/5/28/70; dwarven skill/fallback and common skill/auto cases; learnable/too-low/already-known/scroll-count cases. Cross-checked against real CommonCraftSkills.js.
- Gap status: `partial` - Threshold table, automatic skills and learning/consumption match pre-cutover JS; no confirmed numeric mismatch. Residual: 101 recipe scrolls and 168 other referenced items are missing from the item catalog, so affected recipes cannot be learned/crafted end-to-end (issue 318); JS fetchDwarvenCraftLevel class fallback vs native class_motion.is_crafter fallback has no confirmed mismatch but lacks a direct vector; runtime recipe-book/level-up reconcile tests should be extended.
- Issue: [#318](https://github.com/TON14/L2Solo/issues/318)
- Plan: Resolve missing recipe scrolls/items under issue 318; add a class-fallback vector/test if a differing class appears; add recipe learning/known/low-level/level-up reconcile tests matching craft.json; cross-link the native recipe parser/census under craft.recipe_data.

##### `craft.material_and_limits` - Craft material plan, inventory/stack/weight limits, success roll and consume-on-failure

- Rule mapping: registry rule `craft.material_and_limits`
- Area: Crafting and recipes
- In scope: yes
- Formula: materialPlan(required, bag) = aggregate required by selfId, consume non-equipped matching rows in order, fail if any left > 0; productStackAllowed: 0 < existing + productCount <= MAX_STACK; neededSlots = hasExisting ? 0 : stackable ? 1 : productCount; netAdded = neededSlots - freedSlots; capacityOk = netAdded <= 0 || items + netAdded <= capacity; deltaLoad = productMass*productCount - consumedLoad; weightOk = !(deltaLoad > 0 && load + deltaLoad > maxLoad); success = successRate >= 100 || roll < successRate; mpAfter = allowed ? mp - mpCost : mp (MP precheck mp >= mpCost; rejected crafts leave MP unchanged); materials consumed and MP deducted for admitted crafts regardless of success/failure
- Model: C4Spec/Craft.lean exact integer/rational model of material-plan aggregation, product stack/MAX_STACK bounds, capacity/freed-slot projection, weight-delta admission, success roll and consume-on-failure outcome; craft.json pins material plan (6 cases), craft limits (9), success rates {100,60,70,25} (11) and MP pre-deduction check (4; rejected crafts leave MP unchanged).
- C4 authority: C4 recipe crafting materials/MP/success/capacity semantics > pre-cutover JS RecipeCrafting/CraftMaterials parity > native craft.rs and persistence craft_items
- Semantic owner: l2-server craft.rs material/limit planning + persistence craft_items atomic execution; row owner: cov-d2
- Public citations: `l2solo-js-backpack`, `l2solo-js-c4-recipe-items`, `l2solo-js-craft-materials`, `l2solo-js-inventory-limits`, `l2solo-js-recipe-crafting`, `l2solo-js-weight-penalty`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Craft.lean`; status `proven`; theorems `C4Spec.Proofs.Craft.craftSuccess_known_values`, `C4Spec.Proofs.Craft.craftOutcome_failure_consumes`, `C4Spec.Proofs.Craft.craftOutcome_success_produces`, `C4Spec.Proofs.Craft.productStackAllowed_known_values`, `C4Spec.Proofs.Craft.neededProductSlots_known_values`, `C4Spec.Proofs.Craft.craftCapacityFits_known_values`, `C4Spec.Proofs.Craft.craftLoadFits_consumed_offsets`, `C4Spec.Proofs.Craft.craftLoadFits_under_max`, `C4Spec.Proofs.Craft.craftLoadFits_over_max`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/craft.json`
- Rust implementation: pureCore: `crates/l2-server/src/game_server/craft.rs::build_material_plan`, `crates/l2-server/src/game_server/craft.rs::check_craft_limits`; runtime: `crates/l2-server/src/game_server/craft.rs::on_recipe_item_make_self`, `crates/l2-server/src/persistence.rs::craft_items`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Actor/Backpack.js`, `src/GameServer/Crafting/CraftMaterials.js`, `src/GameServer/Crafting/RecipeCrafting.js`, `src/GameServer/Inventory/InventoryLimits.js`, `src/GameServer/Items/C4RecipeItems.js`, `src/GameServer/Items/C4WeightPenalty.js`; symbols `MAX_CAPACITY`, `RECIPE_DATA_PATH`, `applyCommittedCraft`, `applyResurrection`, `canHumanCraft`, `canResurrectTarget`, `capacity`, `checkCraftLimits`, `consumeSoulshot`, `consumeSpiritshot`, `consumedValid`, `craftSelf`, `deleteItem`, `effect`, `fetchAutoShot`, `fetchAutoSpiritshot`, `fetchSelectedResurrectionTarget`, `forActor`, `loadRecipeItems`, `materialPlan`, `nativeSource`, `penalty`, `resolve`, `resolveByProductId`, `resolveByRecipeId`, `shotChargeInfo`, `sync`, `useItem`, `useResurrectionItem`, `useSkillItem`
- Data audit: craft.json: 6 material-plan cases (single, duplicate requirement aggregation, two materials, equipped row skipped, insufficient, missing) cross-checked against real CraftMaterials.materialPlan; 9 limit cases (new stack, merge, stack overflow, freed slot offsets, full bag, non-stackable slots, weight delta ok/over/offset); 11 success-roll cases for 100/60/70/25/0; 4 MP pre-deduction cases (allowed deducts; insufficient MP rejects and leaves MP unchanged); recipe success-rate data census in d2-baseline.
- Gap status: `partial` - Success/MP/consume-on-failure semantics and normal limit arithmetic match pre-cutover JS; no confirmed numeric bug. MP is validated before deduction: native craft.rs computes next_mp = (mp - mp_cost).max(0) only after checking mp >= mp_cost, and persistence craft_items receives next_mp, so a rejected craft leaves MP unchanged. Residual guard parity (discovery G3): native craft guards check alive/not-busy/known/level only and omit the JS private-store/trade/pet-locked checks; consumedValid pet-locked and material validation are not mirrored; native product-stack matching filters enchant == 0 while JS matches by selfId; native material plan sorts candidates by row id while JS preserves backpack order; missing item references block many recipes (issue 318).
- Issue: [#337](https://github.com/TON14/L2Solo/issues/337)
- Plan: Add private-store/trade/pet-locked guard parity and shared material validation (issue 337); decide product-stack enchant key and row-count convention with inventory.slot_accounting; add failure-consumes/rollback and guard tests matching craft.json; resolve missing recipe materials/items under issue 318.

##### `craft.manufacture_station` - Manufacture/recipe shop and public station rules (feature gap)

- Rule mapping: registry rule `craft.manufacture_station`
- Area: Crafting and recipes
- In scope: yes
- Formula: batchAllowed = 1 <= batches <= 64; stationBatchPrice = unitPrice * batches; stationMaterials = materials with rows matching recipeItemId removed; bot order: always succeeds and non-100% recipes require batches == 1; crafter MP cost = 0 for public stations; customer capacity/weight/MP/level/known-recipe/distance guards apply
- Model: C4Spec/Craft.lean models batch range, station batch price and station scroll stripping; craft.json has 5 batch, 3 station-strip (cross-checked against StationRecipe.forStation) and 5 station-order vectors. Native runtime/feature is absent.
- C4 authority: C4 recipe-shop availability plus L2Solo pre-cutover JS manufacture-shop/public-station policy; native feature decision required
- Semantic owner: no native domain: client_requests.rs returns ActionFailed for RecipeShop*; pre-cutover JS Crafting/ManufactureShop.js + StationRecipe.js are the reference; row owner: cov-d2
- Public citations: `l2solo-js-craft-materials`, `l2solo-js-manufacture-shop`, `l2solo-js-recipe-crafting`, `l2solo-js-station-recipe`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Craft.lean`; status `proven`; theorems `C4Spec.Proofs.Craft.stationBatchAllowed_known_values`, `C4Spec.Proofs.Craft.stationBatchPrice_known_values`, `C4Spec.Proofs.Craft.stripRecipeScroll_known_values`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/craft.json`
- Rust implementation: pureCore: `crates/l2-server/src/game_server/craft.rs::craft_level_for`; runtime: `crates/l2-server/src/game_server/client_requests.rs::on_recipe_shop_manage_list`, `crates/l2-server/src/game_server/client_requests.rs::on_recipe_shop_make_info`, `crates/l2-server/src/game_server/client_requests.rs::on_recipe_shop_make_item`, `crates/l2-server/src/game_server/client_requests.rs::on_recipe_shop_manage_prev`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Crafting/CraftMaterials.js`, `src/GameServer/Crafting/ManufactureShop.js`, `src/GameServer/Crafting/RecipeCrafting.js`, `src/GameServer/Crafting/StationRecipe.js`; symbols `applyCommittedCraft`, `canHumanCraft`, `checkCraftLimits`, `consumedValid`, `craft`, `craftSelf`, `forStation`, `makeInfo`, `materialPlan`, `open`, `publish`
- Data audit: craft.json manufacture_station vectors: batches 0/1/2/64/65 with unit price 1000 and batch price; 3 station material-strip cases (scroll in materials, no scroll, only scroll) cross-checked against real StationRecipe.forStation; 5 order cases for human/bot success rate and batch limits. No native manufacture-shop tests or vectors exist.
- Gap status: `open` - Feature gap (D2-9, issue 339): native client_requests.rs documents no native manufacture/recipe-shop domain (RecipeShopManageList/MessageSet/ListSet/ManageQuit/MakeInfo/MakeItem/ManagePrev all rejected or no-op), StationRecipe is not ported, and there is no RecipeShop packet surface. The deterministic station rules are modeled and vector-pinned so an implementation starts from a checked contract. Multi-sell/luxury shop and buy stores are other feature gaps in the same issue.
- Issue: [#339](https://github.com/TON14/L2Solo/issues/339)
- Plan: Make the scope decision for manufacture/recipe shops and public stations: if in scope, implement management/batch pricing/station strip/guards/settlement and add runtime/golden tests against craft.manufacture_station vectors and StationRecipe; if out of scope, record an explicit out-of-scope/feature-gap decision and cross-link issues 291/289. Do not mix with self-craft fixes.

##### `enchant.valid_target` - Enchant scroll catalog, target/category/grade validity and max level

- Rule mapping: registry rule `enchant.valid_target`
- Area: Enchant and crystal rules
- In scope: yes
- Formula: resolveScroll(selfId) from 30-entry catalog -> {grade, target, scrollType}; category(kind) = weapon if kind contains Weapon; accessory if kind contains Armor and lowercase kind contains jewel; else armor if Armor; else none; validTarget = scrollTargetMatches(category, scroll.target) && itemGrade == scroll.grade && selfId not in fishingRod/heroWeapon && amount == 1; maxEnchantFor(configured) = configured < 1 ? 32767 : min(configured, 32767); levelAllowed = oldLevel < maxEnchant
- Model: C4Spec/Enchant.lean exact catalog/target/grade/max model (28 audited Enchant theorems in total); enchant-rules.json has 30 catalog vectors, 9 category, 9 grade, 11 target, 5 max, 5 level-allowed vectors; catalog/category/grade vectors cross-checked against real C4EnchantScrolls.js and C4EnchantRules.js.
- C4 authority: C4 enchant scroll/target/grade/max rules and public scroll catalog > pre-cutover JS C4EnchantScrolls/C4EnchantRules/EnchantLimits parity > native l2-items-core enchant_rules and enchant.rs plan validation
- Semantic owner: l2-items-core enchant_rules.rs scroll/category/target helpers + l2-server enchant.rs validate_enchant_plan; row owner: cov-d2
- Public citations: `l2solo-js-c4-enchant-rules`, `l2solo-js-c4-enchant-scrolls`, `l2solo-js-enchant`, `l2solo-js-enchant-limits`, `l2solo-rust-items-core-enchant`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Enchant.lean`; status `proven`; theorems `C4Spec.Proofs.Enchant.enchantScrollCatalog_size`, `C4Spec.Proofs.Enchant.resolveEnchantScroll_known_values`, `C4Spec.Proofs.Enchant.scrollTargetMatches_known_values`, `C4Spec.Proofs.Enchant.validTarget_weapon_requires_weapon_scroll`, `C4Spec.Proofs.Enchant.validTarget_armor_requires_armor_scroll`, `C4Spec.Proofs.Enchant.validTarget_accepts_matching`, `C4Spec.Proofs.Enchant.validTarget_rejects_grade_mismatch`, `C4Spec.Proofs.Enchant.validTarget_rejects_fishing_rod`, `C4Spec.Proofs.Enchant.validTarget_rejects_hero_weapon`, `C4Spec.Proofs.Enchant.validTarget_rejects_stacked_target`, `C4Spec.Proofs.Enchant.maxEnchantFor_known_values`, `C4Spec.Proofs.Enchant.maxEnchantFor_le_hard_limit`, `C4Spec.Proofs.Enchant.enchantLevelAllowed_known_values`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/enchant-rules.json`
- Rust implementation: pureCore: `crates/l2-items-core/src/enchant_rules.rs::resolve_enchant_scroll`, `crates/l2-items-core/src/enchant_rules.rs::enchant_category`, `crates/l2-items-core/src/enchant_rules.rs::valid_enchant_target`, `crates/l2-items-core/src/enchant_rules.rs::max_enchant_for`, `crates/l2-c4-rules-core/src/lib.rs::is_magic_weapon`; runtime: `crates/l2-server/src/game_server/enchant.rs::validate_enchant_plan`, `crates/l2-server/src/game_server/enchant.rs::on_enchant_item_with_config`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Enchant.js`, `src/GameServer/EnchantLimits.js`, `src/GameServer/Items/C4EnchantRules.js`, `src/GameServer/Items/C4EnchantScrolls.js`; symbols `CRYSTAL_BONUS`, `CRYSTAL_IDS`, `DEFAULTS`, `ENCHANT_SCROLLS`, `categoryOf`, `chanceFor`, `configFor`, `crystalAmount`, `crystalCount`, `isSafe`, `maxFor`, `resolve`, `runEnchant`, `validTarget`
- Data audit: enchant-rules.json valid_target vectors: all 30 scroll catalog entries (A/B/C/D/S x weapon/armor x normal/crystal/blessed) cross-checked against real C4EnchantScrolls.resolve; 9 category cases and 9 grade cases cross-checked against C4EnchantRules.categoryOf/gradeOf; 11 target validity cases (match, target/grade mismatch, fishing rod 6529/7560, hero 7816, stacked target); 5 max config and 5 level-allowed cases.
- Gap status: `partial` - Catalog, category/grade, target validity, fishing-rod/hero exclusions and max-level clamping match JS/C4; no confirmed numeric mismatch. Residual runtime state guards (issue 347): pre-cutover JS Enchant.js refuses while active trade/private store/mounted or casts/hits are present; native checks only alive + active cast/pending hit/skill approach (private store/trade/mounted omitted). Enchant config overrides are issue 321 ([Enchant] INI unparsed). Magic-weapon classification uses the shared is_magic_weapon helper.
- Issue: [#347](https://github.com/TON14/L2Solo/issues/347)
- Cross domains: D3
- Plan: Add trade/private-store/mounted guard parity in enchant.rs (issue 347); parse and thread [Enchant] config (issue 321); add runtime tests for catalog/target/max and magic-weapon classification; keep packet ordering in golden/live tests.

##### `enchant.chance_and_safe` - Enchant success chances, safe-zone thresholds and roll predicate

- Rule mapping: registry rule `enchant.chance_and_safe`
- Area: Enchant and crystal rules
- In scope: yes
- Formula: baseChance(weapon, magic) = magic ? 40 : 66; baseChance(armor) = 52; baseChance(accessory) = 54; chance = safe ? 100 : baseChance; safe = level < safeMax || (category == armor && slot == 15 && level < safeMaxFull); success = (rng * 100) < chance; safeMax default 3, safeMaxFull default 4; maxEnchant default 32767
- Model: C4Spec/Enchant.lean exact integer chance table and safe-zone predicate (28 audited Enchant theorems in total); enchant-rules.json has 10 chance vectors (fighter/magic, normal/blessed/crystal, safe 100, config overrides weaponChance 100/crystalAccessoryChance 75) and 9 safe vectors (slot 15 armor 3/4, non-full-body, accessory, safeMax/safeMaxFull variants).
- C4 authority: C4 enchant success-rate table and safe-zone thresholds > pre-cutover JS C4EnchantRules/Enchant.js/config parity > native enchant_rules.rs and default chance constants
- Semantic owner: l2-items-core enchant_rules.rs chance/safe helpers + l2-server enchant.rs validation/roll; row owner: cov-d2
- Public citations: `l2solo-js-c4-enchant-rules`, `l2solo-js-default-config`, `l2solo-js-enchant`, `l2solo-js-enchant-limits`, `l2solo-rust-c4-rules-verified`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Enchant.lean`; status `proven`; theorems `C4Spec.Proofs.Enchant.baseChance_known_values`, `C4Spec.Proofs.Enchant.chanceFor_safe_is_100`, `C4Spec.Proofs.Enchant.chanceFor_non_safe_known_values`, `C4Spec.Proofs.Enchant.baseChance_le_hundred`, `C4Spec.Proofs.Enchant.chanceFor_le_hundred`, `C4Spec.Proofs.Enchant.isSafeEnchant_default_below_three`, `C4Spec.Proofs.Enchant.isSafeEnchant_full_body_armor`, `C4Spec.Proofs.Enchant.isSafeEnchant_full_body_disabled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/enchant-rules.json`
- Rust implementation: pureCore: `crates/l2-items-core/src/enchant_rules.rs::enchant_chance`, `crates/l2-items-core/src/enchant_rules.rs::is_safe_enchant`, `crates/l2-c4-rules-verified/src/lib.rs::default_weapon_enchant_chance_pct`; runtime: `crates/l2-server/src/game_server/enchant.rs::validate_enchant_plan`, `crates/l2-server/src/game_server/enchant.rs::on_enchant_item_with_config`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `config/default.ini`, `src/GameServer/Enchant.js`, `src/GameServer/EnchantLimits.js`, `src/GameServer/Items/C4EnchantRules.js`; symbols `CRYSTAL_BONUS`, `CRYSTAL_IDS`, `DEFAULTS`, `categoryOf`, `chanceFor`, `configFor`, `crystalAmount`, `crystalCount`, `isSafe`, `maxFor`, `playerWarehouseSlots`, `runEnchant`, `validTarget`
- Data audit: enchant-rules.json chance/safe vectors: 10 chance cases (weapon fighter/magic 66/40, armor 52, accessory 54, blessed/crystal defaults, safe 100, config overrides) cross-checked against real C4EnchantRules.chanceFor; 9 safe cases (level 0/2/3, weapon/armor/accessory, slot 15 vs 10, full-body 3/4, safeMax 2/3, safeMaxFull 0/4) from the safe predicate.
- Gap status: `partial` - Defaults and safe thresholds match JS/C4 (safeMax 3, full-body 4, strict < roll); the RNG roll is runtime tested-only. Native gap (D2-13, issue 321): config/default.ini [Enchant] options (chances, maxWeapon/maxArmor/maxAccessory, safeMax/safeMaxFull) are never parsed by config.rs and on_enchant_item always uses EnchantConfig::default(), while JS configFor merges global options; tests bypass with on_enchant_item_with_config. Guard parity gaps are issue 347.
- Issue: [#321](https://github.com/TON14/L2Solo/issues/321)
- Cross domains: D3
- Plan: Parse [Enchant] INI options into EnchantConfig and pass them at the hot enchant entry, keeping C4 defaults when absent; add config-override vectors/tests and safe/roll boundary tests (issue 321); align state guards with issue 347.

##### `enchant.outcome_and_break` - Enchant outcome transition (safe/success/blessed-fail/break) and runtime transaction

- Rule mapping: registry rule `enchant.outcome_and_break`
- Area: Enchant and crystal rules
- In scope: yes
- Formula: effectiveMax = maxLevel == 0 ? 32767 : maxLevel; invalid = effectiveMax > 32767 || level >= effectiveMax; result = invalid ? reject : (level < safeLevel || success) ? {level+1, broken:false} : blessed ? {0, broken:false} : {0, broken:true}; caller safeLevel = safe ? old+1 : 0
- Model: l2-economy-verified apply_enchant with EconomyLean.Proofs.apply_enchant_spec (exact transition + bounds); C4Spec/Enchant.lean supplies the catalog/target/chance/safe/crystal context; enchant-rules.json has 9 outcome vectors (safe step, success, break, blessed fail, max boundaries, unlimited 0, >32767 reject, safe override).
- C4 authority: C4 enchant outcome/break rules and blessed/safe semantics > pre-cutover JS Enchant.js/EconomyNative parity > verified l2-economy-verified apply_enchant
- Semantic owner: l2-economy-verified apply_enchant + l2-server enchant.rs confirmation/persistence mapping; row owner: cov-d2
- Public citations: `l2solo-js-c4-enchant-rules`, `l2solo-js-economy-native`, `l2solo-js-enchant`, `l2solo-rust-economy-verified`
- Lean: module `crates/l2-economy-lean/EconomyLean/Proofs.lean`; status `proven`; theorems `EconomyLean.Proofs.apply_enchant_spec`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/enchant-rules.json`
- Rust implementation: pureCore: `crates/l2-economy-verified/src/lib.rs::apply_enchant`; runtime: `crates/l2-server/src/game_server/enchant.rs::on_enchant_item_with_config`, `crates/l2-server/src/game_server/enchant.rs::validate_enchant_plan`, `crates/l2-server/src/persistence.rs::enchant_inventory_item`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/EconomyNative.js`, `src/GameServer/Enchant.js`, `src/GameServer/Items/C4EnchantRules.js`; symbols `CRYSTAL_BONUS`, `CRYSTAL_IDS`, `DEFAULTS`, `MAX_ADENA`, `MAX_STACK`, `WAREHOUSE_DEPOSIT_FEE_PER_SLOT`, `categoryOf`, `chanceFor`, `configFor`, `crystalAmount`, `crystalCount`, `isSafe`, `maxFor`, `mergeStacks`, `runEnchant`, `splitStack`, `transferAdena`, `validTarget`, `warehouseDeposit`, `warehouseDepositFee`, `warehouseWithdraw`
- Data audit: enchant-rules.json outcome vectors: safe step (level 2 safeLevel 3), normal success, normal fail break, blessed fail, level == max reject, level just below max, maxLevel 0 unlimited 32766, maxLevel 40000 reject, safe-level overrides success flag; expected from the proven transition.
- Gap status: `partial` - The pure transition matches JS/C4 and is proven/wired (apply_enchant); runtime persistence checks target amount 1/enchant/selfId and scroll amount, scroll consumed on break, blessed fail no break. Remaining gaps: runtime state guards (issue 347: trade/private store/mounted/casts/hits) and [Enchant] config overrides (issue 321); runtime RNG roll, SQL transaction and console/packet mapping are tested-only; break crystal yield is covered by enchant.crystal_yield.
- Issue: [#347](https://github.com/TON14/L2Solo/issues/347)
- Cross domains: D3
- Plan: Add guard parity (issue 347) and config wiring (issue 321); add runtime outcome-matrix tests for blessed/break/max-level and target/scroll invalidation; keep golden enchant packet coverage and the proven pure-transition contract.

##### `enchant.crystal_yield` - Break crystal count, grade/level bonus, break penalty and crystal item ids

- Rule mapping: registry rule `enchant.crystal_yield`
- Area: Enchant and crystal rules
- In scope: yes
- Formula: crystalCount(base, grade, isWeapon, level) = 0 if base <= 0; base if unknown grade or level <= 0; weapon: base + weaponBonus*(level > 3 ? 2*level-3 : level); armor: base + armorBonus*(level > 3 ? 3*level-6 : level); breakYield = max(1, crystalCount - floor((base+1)/2)); crystalId(D/C/B/A/S) = 1458/1459/1460/1461/1462
- Model: C4Spec/Enchant.lean exact integer crystal model (bonus table, base/level/unknown-grade branches, over-enchant steps, penalty floor and max(1) break floor); enchant-rules.json pins 76 grade/weapon/armor/level crystal vectors (base 100 plus base 0/50/100 anchors), 6 crystal-id vectors and 4 break cases; crystal-id/bonus tables match real C4EnchantRules constants.
- C4 authority: C4 enchant crystal count and break-yield rules > pre-cutover JS C4EnchantRules/Enchant.js parity > native l2-items-core enchant_rules helpers
- Semantic owner: l2-items-core enchant_rules.rs crystal helpers + l2-server enchant.rs break path and persistence crystal merge; row owner: cov-d2
- Public citations: `l2solo-data-items-tree`, `l2solo-js-c4-enchant-rules`, `l2solo-js-enchant`, `l2solo-rust-items-core-enchant`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Enchant.lean`; status `proven`; theorems `C4Spec.Proofs.Enchant.crystalIdForGrade_known_values`, `C4Spec.Proofs.Enchant.crystalCount_base_zero`, `C4Spec.Proofs.Enchant.crystalCount_known_values`, `C4Spec.Proofs.Enchant.crystalCount_ge_base`, `C4Spec.Proofs.Enchant.breakCrystalYield_ge_one`, `C4Spec.Proofs.Enchant.breakCrystalYield_le_crystalCount`, `C4Spec.Proofs.Enchant.breakCrystalYield_known_values`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/enchant-rules.json`
- Rust implementation: pureCore: `crates/l2-items-core/src/enchant_rules.rs::crystal_count`, `crates/l2-items-core/src/enchant_rules.rs::break_crystal_yield`, `crates/l2-items-core/src/enchant_rules.rs::crystal_id_for_grade`, `crates/l2-items-core/src/enchant_rules.rs::crystal_bonus`; runtime: `crates/l2-server/src/game_server/enchant.rs::on_enchant_item_with_config`, `crates/l2-server/src/persistence.rs::enchant_inventory_item`, `crates/l2-server/src/data_loader.rs::insert_item_row`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Enchant.js`, `src/GameServer/Items/C4EnchantRules.js`; symbols `CRYSTAL_BONUS`, `CRYSTAL_IDS`, `DEFAULTS`, `categoryOf`, `chanceFor`, `configFor`, `crystalAmount`, `crystalCount`, `isSafe`, `maxFor`, `runEnchant`, `validTarget`
- Data audit: enchant-rules.json crystal vectors: 76 grade (D/C/B/A/S/NONE) x weapon/armor x level (0/1/3/4/5/10) cases at base 100 plus base 0/50/100 anchors, expected count and breakYield; 6 crystal-id vectors; 4 break-penalty cases (100 D weapon +3 = 320, 100 B weapon +4, 50 A armor +4, base 0 -> 1); data/Items base crystal counts are read by the loader.
- Gap status: `closed` - Formulas match pre-cutover JS/C4 as read: grade mapping, over-enchant steps, base-zero, unknown-grade fallback, break penalty floor((base+1)/2) and max(1) floor; crystal is added stackable with enchant 0 and merged; crystal stack overflow rolls back the whole enchant. No confirmed numeric mismatch; pure helpers in l2-items-core are covered by C4Spec/Enchant and vectors (not Aeneas-refined). Runtime break with known base crystals and crystal stack merge can be tested further.
- Issue: none
- Cross domains: D3
- Plan: Keep the model/vectors; consider moving enchant_rules integer helpers into a verified crate for Aeneas refinement; add a runtime break test with known base crystals/high enchant and crystal stack merge/rollback; pin public C4 crystal references when available.

##### `store.limits_and_restrictions` - Private store limits, title/row guards, listing restrictions and buy-store gap

- Rule mapping: registry rule `store.limits_and_restrictions`
- Area: Private stores and settlement
- In scope: yes
- Formula: sellLimit(race, level) = 3 + (race == 4 ? 1 : 0) + clamp(level, 0, 8); buyLimit(race, level) = 4 + (race == 4 ? 1 : 0) + clamp(level, 0, 8); titleValid = length <= 52; rowCountAllowed = 1 <= count <= limit; restricted(selfId, kind, class2) = selfId in {0,57,3870} || selfId in 6834..6841 || selfId in {5789,5790} || kind in {Other.Quest, Other.PetCollar} || class2 == 3; sell row: !equipped && !petLocked && count in 1..owned && price >= 0 && unique objectId; buy row: !restricted && enchant in i16 && count >= 1 && price >= 1 && unique selfId
- Model: C4Spec/Store.lean exact limit/restriction predicates (14 audited Store theorems in total); store.json has 112 limit vectors (races 0..5 x levels -1/0/1/4/8/9/8.5/"4"/null x type 1/3, cross-checked against real PrivateStoreLimits.tradeLimit), max-limit, title (0/1/52/53), row-count and 18 sell/buy row cases.
- C4 authority: C4 private-store limits (Expand Trade 1370), restrictions and title/row rules; public C4 skill page; pre-cutover JS PrivateStoreLimits/PrivateStore parity
- Semantic owner: l2-server private_store.rs sell-store creation/listing + warehouse_limits.rs limit helpers; row owner: cov-d2
- Public citations: `l2hub-c4-skill-1370-expand-trade`, `l2solo-js-private-store`, `l2solo-js-private-store-limits`, `l2solo-js-response-index`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Store.lean`; status `proven`; theorems `C4Spec.Proofs.Store.storeSellLimit_known_values`, `C4Spec.Proofs.Store.storeBuyLimit_known_values`, `C4Spec.Proofs.Store.storeSellLimit_le_twelve`, `C4Spec.Proofs.Store.storeBuyLimit_le_thirteen`, `C4Spec.Proofs.Store.storeTitleValid_known_values`, `C4Spec.Proofs.Store.storeRowCountAllowed_known_values`, `C4Spec.Proofs.Store.buyStorePriceValid_known_values`, `C4Spec.Proofs.Store.isRestrictedStoreItem_known_values`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/store.json`
- Rust implementation: pureCore: `crates/l2-server/src/warehouse_limits.rs::private_sell_limit`, `crates/l2-server/src/warehouse_limits.rs::private_buy_limit`; runtime: `crates/l2-server/src/game_server/private_store.rs::sell_limit`, `crates/l2-server/src/game_server/private_store.rs::send_ex_storage_max_count`, `crates/l2-server/src/game_server/private_store.rs::is_restricted_store_item`, `crates/l2-server/src/game_server/private_store.rs::on_private_store_list_sell`, `crates/l2-server/src/game_server/private_store.rs::on_private_store_title`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Network/Response/index.js`, `src/GameServer/PrivateStore.js`, `src/GameServer/PrivateStoreLimits.js`; symbols `EXPAND_TRADE`, `HITFLAG_USESS`, `SOULSHOT_GRADES`, `checkRowCount`, `exStorageMaxCount`, `forActor`, `isRestrictedTemplate`, `publishBuy`, `publishSell`, `skillLevel`, `skillStarted`, `soulshotFlags`, `soulshotGrade`, `tradeLimit`
- Data audit: store.json limits/restrictions vectors: 112 race/level/type limit vectors cross-checked against real PrivateStoreLimits.tradeLimit (MAX_SELL_LIMIT 12 / MAX_BUY_LIMIT 13), title/row-count/buy-price cases and 18 sell/buy row restriction cases (normal potion, Adena, quest, pet collar, pet-locked, equipped, seal, regalia, over-owned, negative/zero price, duplicate object, buy enchant/price/duplicate).
- Gap status: `partial` - Limit formulas, title/row guards and restricted-template set match pre-cutover JS for implemented sell stores; native buy-store creation (WTB) and selling into a buy store are absent (feature gap, issue 339, client_requests comments 0x90/0x91/0x96). Pet-locked listing guard is missing natively (issue 337); native sell-listing price has no upper bound except the i32 wire at purchase (JS Number.isSafeInteger); store revision/stock policies are covered by store.settlement_conservation. ExStorageMaxCount fields match JS.
- Issue: [#339](https://github.com/TON14/L2Solo/issues/339)
- Plan: Decide the buy-store feature scope (issue 339); add the shared pet-locked guard to listing (issue 337); add limit-boundary, restricted-item, title and self-purchase tests matching store.json; keep ExStorage fields aligned with warehouse.capacity; document the price upper-bound policy.

##### `store.settlement_conservation` - Buy-from-sell-store settlement conservation and atomicity

- Rule mapping: registry rule `store.settlement_conservation`
- Area: Private stores and settlement
- In scope: yes
- Formula: lines 1..12; each line has unique objectId >= 1 (duplicate objectId rejects); per line amount in 1..i32max, price in 0..i32max, lineTotal = amount*price <= i32max; required stock per (selfId, enchant) = sum of line amounts <= seller stock; grandTotal = sum(lineTotal) <= i32max && buyerAdena >= grandTotal && sellerAdena + grandTotal <= MAX_ADENA && seller owns amount; after: buyerAdena -= grandTotal, sellerAdena += grandTotal; item key totals buyer+seller unchanged; buyer delivered total per key <= MAX_STACK; Adena conserved
- Model: C4Spec/Store.lean exact buy-settlement invariant model; store.json has 9 settlement scenarios with before/after Adena and item maps, conservation flags and rejection reasons (single/multi-line, zero price, underfunded, seller cap, stock short, duplicate objectId (same objectId twice), enchant-keyed stock, buyer stack overflow).
- C4 authority: C4 player-store settlement conservation and no-NPC-tax rule > pre-cutover JS PrivateStore/database settlement parity > native persistence buy_items_from_live_private_store transaction
- Semantic owner: l2-server persistence buy_items_from_live_private_store + private_store.rs buy runtime; row owner: cov-d2
- Public citations: `l2solo-js-bot-trade-service`, `l2solo-js-castle-finance`, `l2solo-js-economy-native`, `l2solo-js-private-store`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Store.lean`; status `proven`; theorems `C4Spec.Proofs.Store.settleStoreBuy_item_conserved`, `C4Spec.Proofs.Store.settleStoreBuy_adena_conserved`, `C4Spec.Proofs.Store.settleStoreBuy_buyer_debit`, `C4Spec.Proofs.Store.settleStoreBuy_seller_cap`, `C4Spec.Proofs.Store.canSettleStoreBuy_underfunded`, `C4Spec.Proofs.Store.canSettleStoreBuy_zero_price`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/store.json`
- Rust implementation: pureCore: `crates/l2-economy-verified/src/lib.rs::transfer_adena`, `crates/l2-economy-verified/src/lib.rs::split_stack`, `crates/l2-economy-verified/src/lib.rs::merge_stacks`; runtime: `crates/l2-server/src/persistence.rs::buy_items_from_live_private_store`, `crates/l2-server/src/game_server/private_store.rs::on_private_store_buy`, `crates/l2-server/src/game_server/private_store.rs::on_interact_with_private_store`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Bot/BotTradeService.js`, `src/GameServer/EconomyNative.js`, `src/GameServer/PrivateStore.js`, `src/GameServer/Siege/CastleFinance.js`; symbols `MAX_ADENA`, `MAX_STACK`, `STARTING_TAX`, `WAREHOUSE_DEPOSIT_FEE_PER_SLOT`, `checkRowCount`, `creditTax`, `distributeTax`, `finishCommit`, `inventoryCapacity`, `isRestrictedTemplate`, `mergeStacks`, `prepareCommit`, `publishBuy`, `publishSell`, `splitStack`, `taxQuote`, `territoryTax`, `transferAdena`, `transferEntries`, `validateLine`, `warehouseDeposit`, `warehouseDepositFee`, `warehouseWithdraw`
- Data audit: store.json settlement vectors: 9 scenarios covering single-line, multi-line, zero-price allowed, buyer underfunded, seller Adena cap, stock short, duplicate objectId (same objectId twice; stock is aggregated per selfId+enchant and same-item lines with distinct objectIds are allowed by the same model), enchant-keyed stock and buyer stack overflow; expected maps/totals from the C4Spec/Store conservation model and pre-cutover settlement semantics.
- Gap status: `partial` - Native buy-from-sell-store conservation design is sound by inspection (validation, one IMMEDIATE transaction, debit/credit same total, cap checks, capacity/weight, rollback, tests). Differences: buy stores and selling into buy stores are absent (issue 339); native capacity check counts existing rows - freed slots + added slots > capacity without the trade max(current, limit) allowance, affecting only already-over-capacity buyers (edge); native inserts received non-stackable rows at slot 0; seller stock/revision validation covered by runtime tests; uniqueness is keyed by objectId (native row.object_id validation) while stock and conservation are aggregated by selfId+enchant; SQL and f64 weight tested-only.
- Issue: [#339](https://github.com/TON14/L2Solo/issues/339)
- Plan: Decide buy-store scope and implement settlement/selling into buy stores if in scope (issue 339); decide/enforce the buyer over-capacity allowance and slot policy consistently with trade.capacity_guards; add randomized/additional buy conservation tests and package-sale/price-stock-mismatch cases; keep immediate transaction rollback tests.

##### `item.pet_locked_guards` - Pet-locked item predicate and per-boundary guards

- Rule mapping: registry rule `item.pet_locked_guards`
- Area: Item data invariants
- In scope: yes
- Formula: petLocked(item) = item.petInUse || item.petMeta.dead || item.petMeta.expired; boundaryGuard(boundary, item) = otherwiseEligible(boundary, item) && !petLocked(item) for boundary in {sell, trade, warehouse-deposit, warehouse-withdraw, private-store, drop, craft-material}
- Model: C4Spec/Items.lean models petLocked(inUse, dead, expired) with iff/false characterizations; item-rules.json pins the pet-state matrix and the per-boundary allowed/refused table, cross-checked against real pre-cutover Item.fetchPetLocked.
- C4 authority: C4 pet item lock semantics and per-boundary item eligibility > pre-cutover L2Solo JS fetchPetLocked and boundary guards > native pet follow-up scope
- Semantic owner: l2-items-core paperdoll/shared item predicate + l2-server shop/trade/warehouse/store/craft/drop guards; row owner: cov-d2
- Public citations: `l2solo-js-backpack`, `l2solo-js-bot-trade-service`, `l2solo-js-item`, `l2solo-js-npc-sell-rules`, `l2solo-js-personal-warehouse`, `l2solo-js-private-store`, `l2solo-js-recipe-crafting`, `l2solo-js-warehouse-item-rules`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Items.lean`; status `proven`; theorems `C4Spec.Proofs.Items.petLocked_iff`, `C4Spec.Proofs.Items.petLocked_false_iff`, `C4Spec.Proofs.Items.rowAmountValid_known_values`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/item-rules.json`
- Rust implementation: pureCore: `crates/l2-items-core/src/paperdoll.rs::is_drop_restricted`; runtime: `crates/l2-server/src/game_server/shop.rs::can_sell_item`, `crates/l2-server/src/game_server/trade.rs::is_tradeable_item`, `crates/l2-server/src/game_server/warehouse.rs::can_deposit_item`, `crates/l2-server/src/game_server/private_store.rs::is_restricted_store_item`, `crates/l2-server/src/game_server/ground_items.rs::on_drop_item`, `crates/l2-server/src/persistence.rs::sell_to_npc`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Actor/Backpack.js`, `src/GameServer/Bot/BotTradeService.js`, `src/GameServer/Crafting/RecipeCrafting.js`, `src/GameServer/Item/Item.js`, `src/GameServer/Items/NpcSellRules.js`, `src/GameServer/PrivateStore.js`, `src/GameServer/Warehouse/PersonalWarehouse.js`, `src/GameServer/Warehouse/WarehouseItemRules.js`; symbols `applyCommittedCraft`, `applyResurrection`, `canDeposit`, `canHumanCraft`, `canResurrectTarget`, `canSell`, `checkCraftLimits`, `checkRowCount`, `consumeSoulshot`, `consumeSpiritshot`, `consumedValid`, `craftSelf`, `deleteItem`, `fetchAutoShot`, `fetchAutoSpiritshot`, `fetchConsumable`, `fetchSelectedResurrectionTarget`, `fetchStackable`, `finishCommit`, `hasBlockedState`, `inventoryCapacity`, `isRestrictedTemplate`, `isWarehouseNpc`, `npcBuyPrice`, `playerTransfer`, `prepareCommit`, `publishBuy`, `publishSell`, `rows`, `shotChargeInfo`, `transferEntries`, `useItem`, `useResurrectionItem`, `useSkillItem`, `validateLine`, `validateLines`
- Data audit: item-rules.json pet-locked vectors: 5 pet-state rows (in use/dead/expired/none) cross-checked against real Item.fetchPetLocked and 14 boundary rows (sell, trade, warehouse deposit/withdraw, private store, drop, craft material; locked vs alive) from the pre-cutover boundary guards.
- Gap status: `open` - Native gap (D2-6, issue 337): there is no shared pet-locked predicate; sell_to_npc rejects any item carrying pet metadata (stricter than JS for alive unused pets), while can_sell_item, trade, warehouse deposit/withdraw, private-store listing, ground drop and craft material consumption do not check pet-locked state. Native pet state (in use/dead/expired) is not modeled yet; pet reward pipeline is issue 322. The predicate and boundary table are ready as spec/vectors.
- Issue: [#337](https://github.com/TON14/L2Solo/issues/337)
- Cross domains: D1
- Plan: Introduce one shared pet-locked/eligibility predicate and apply it at all seven boundaries; align sell_to_npc with the shared rule (allow alive unused pet items, refuse locked); add pet-state/boundary tests matching item-rules.json; cross-link issue 322 for pet state and issue 337 for the guard work.


### D3 - Combat / stats / skills / effects / enchant

Goal scope: Stats/modifiers/caps; hit/crit/land/resist; physical/magic/blow/overhit; skills/effects/summons; soulshots/spiritshots; regen; weight penalty; weapons/armor/SA; enchant; PvP damage; bitfields/requirements (bv_decide where appropriate).

#### Area inventory

| Area | Rows |
| --- | --- |
| Stats, modifiers and caps | `D3.stats-modifiers-caps`, `stats.effect_stat_keys` |
| Hit, critical, land and resist | `D3.hit-crit-land-resist`, `hit.night`, `crit.physical`, `crit.physical_skill`, `crit.magic` |
| Physical, magic, blow and overhit damage | `D3.physical-magic-blow-overhit`, `damage.target_modifiers` |
| Skills, effects and summons | `D3.skills-effects-summons` |
| Soulshots and spiritshots | `D3.soulshots-spiritshots`, `shot.item_grade_compatibility`, `shot.loading_consumption`, `shot.damage_heal_multipliers` |
| HP/MP/CP regeneration | `D3.regen` |
| Weight penalty | `D3.weight-penalty` |
| Weapons, armor and Special Abilities | `D3.weapons-armor-sa` |
| Enchant and upgrade rules | `D3.enchant-upgrade` |
| PvP damage | `D3.pvp-damage`, `pvp.damage_multiplier` |
| Strong Type NPC combat max HP | `npc.strong_type_max_hp` |
| Bitfields, requirements and bv_decide candidates | `D3.bitfields-requirements` |

#### Rows

| Row | Rule ID | Area | Classification | In scope | Lean | Refinement | Vectors | Gap | Owner | Issue |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `D3.stats-modifiers-caps` | - | Stats, modifiers and caps | open-gap | yes | not-modeled | none | - | partial | lead | [#330](https://github.com/TON14/L2Solo/issues/330) |
| `stats.effect_stat_keys` | `stats.effect_stat_keys` | Stats, modifiers and caps | tested-only | yes | not-modeled | none | 2 | partial | m4-combat-crit | [#330](https://github.com/TON14/L2Solo/issues/330) |
| `D3.hit-crit-land-resist` | - | Hit, critical, land and resist | open-gap | yes | not-modeled | none | - | planned | lead | [#330](https://github.com/TON14/L2Solo/issues/330) |
| `hit.night` | `hit.night` | Hit, critical, land and resist | tested-only | yes | not-modeled | none | 1 | closed | m4-combat-crit | [#330](https://github.com/TON14/L2Solo/issues/330) |
| `crit.physical` | `crit.physical` | Hit, critical, land and resist | tested-only | yes | not-modeled | none | 1 | partial | m4-combat-crit | [#330](https://github.com/TON14/L2Solo/issues/330) |
| `crit.physical_skill` | `crit.physical_skill` | Hit, critical, land and resist | tested-only | yes | not-modeled | none | 1 | partial | m4-combat-crit | [#293](https://github.com/TON14/L2Solo/issues/293) |
| `crit.magic` | `crit.magic` | Hit, critical, land and resist | tested-only | yes | not-modeled | none | 1 | partial | m4-combat-crit | [#330](https://github.com/TON14/L2Solo/issues/330) |
| `D3.physical-magic-blow-overhit` | - | Physical, magic, blow and overhit damage | open-gap | yes | not-modeled | none | - | partial | lead | [#330](https://github.com/TON14/L2Solo/issues/330) |
| `D3.skills-effects-summons` | - | Skills, effects and summons | open-gap | yes | not-modeled | none | - | planned | lead | [#293](https://github.com/TON14/L2Solo/issues/293) |
| `D3.soulshots-spiritshots` | - | Soulshots and spiritshots | open-gap | yes | not-modeled | none | - | open | d3b-shots | [#293](https://github.com/TON14/L2Solo/issues/293) |
| `shot.item_grade_compatibility` | `shot.item_grade_compatibility` | Soulshots and spiritshots | tested-only | yes | proven | none | 1 | closed | d3b-shots | [#331](https://github.com/TON14/L2Solo/issues/331) |
| `shot.loading_consumption` | `shot.loading_consumption` | Soulshots and spiritshots | tested-only | yes | proven | none | 1 | partial | d3b-shots | [#331](https://github.com/TON14/L2Solo/issues/331) |
| `shot.damage_heal_multipliers` | `shot.damage_heal_multipliers` | Soulshots and spiritshots | tested-only | yes | proven | none | 1 | partial | d3b-shots | [#331](https://github.com/TON14/L2Solo/issues/331) |
| `D3.regen` | - | HP/MP/CP regeneration | open-gap | yes | not-modeled | none | - | planned | lead | [#297](https://github.com/TON14/L2Solo/issues/297) |
| `D3.weight-penalty` | - | Weight penalty | open-gap | yes | not-modeled | none | - | planned | lead | [#287](https://github.com/TON14/L2Solo/issues/287) |
| `D3.weapons-armor-sa` | - | Weapons, armor and Special Abilities | open-gap | yes | not-modeled | none | - | planned | lead | - |
| `D3.enchant-upgrade` | - | Enchant and upgrade rules | open-gap | yes | not-modeled | none | - | planned | lead | [#321](https://github.com/TON14/L2Solo/issues/321) |
| `D3.pvp-damage` | - | PvP damage | open-gap | yes | not-modeled | none | - | partial | lead | - |
| `npc.strong_type_max_hp` | `npc.strong_type_max_hp` | Strong Type NPC combat max HP | tested-only | yes | proven | none | 1 | closed | m4-npc | - |
| `D3.bitfields-requirements` | - | Bitfields, requirements and bv_decide candidates | open-gap | yes | not-modeled | none | - | planned | lead | - |
| `damage.target_modifiers` | `damage.target_modifiers` | Physical, magic, blow and overhit damage | tested-only | yes | not-modeled | none | 1 | partial | m4-target | [#330](https://github.com/TON14/L2Solo/issues/330) |
| `pvp.damage_multiplier` | `pvp.damage_multiplier` | PvP damage | tested-only | yes | not-modeled | none | 1 | partial | m4-target | [#330](https://github.com/TON14/L2Solo/issues/330) |

#### Row details

##### `D3.stats-modifiers-caps` - Stats, modifiers and caps

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Stats, modifiers and caps
- In scope: yes
- Formula: stat = base + modifiers; conditional stat application; caps/clamps for combat stats. Registered subsets: crit keys (hit-crit.json) and target/PvP/race/undead/vulnerability/resist keys (damage-modifiers.json); full stat tables/caps remain open.
- Model: Planned: compose the proven stat models with C4 rule-level stat/cap definitions. stats.effect_stat_keys is registered as tested-only for the crit and target/PvP subsets.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-stat-core + l2-hot-combat-core; row owner: lead
- Public citations: none - No citation yet; the owning discovery round adds public C4/Lisvus/Mobius/pre-cutover JS citations before rule registration.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: l2-stat-core, l2-hot-combat-core (EffectStatModifiers/PlayerCombatStats) and l2-server stat_sources/effects/packets/combat/skills/bot paths; crit and target/PvP keys wired in this slice.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Actor/Generics/CalculateStats.js, src/GameServer/Actor/CharacterStatus.js, src/GameServer/Effects/EffectStats.js
- Data audit: hit-crit.json audits the crit modifier keys and sources; damage-modifiers.json audits the target/PvP/race/undead/vulnerability/resist keys, armor-set/equipment/skill-rule key domain and loaded NPC passives; full C4 stat tables/caps remain planned.
- Gap status: `partial` - Crit and target/PvP stat-key subsets are closed by stats.effect_stat_keys (hit-crit.json + damage-modifiers.json audits and runtime tests); flat item key mCritRate on items 6657/6616 (skills 3557/3595), the unconsumed resist accumulator and the wider stat-key domain remain open (issue 330).
- Issue: [#330](https://github.com/TON14/L2Solo/issues/330)
- Plan: Crit keys (pCritDamageMul/Add, mCritRateMul/Add) and target/PvP/race/undead/weapon+element vulnerability/resist keys are wired and audited in stats.effect_stat_keys (hit-crit.json + damage-modifiers.json); remaining work: full C4 stat tables/composition/caps, conditional and situational gating, and the still-dropped keys (flat mCritRate, absorbDam/absorbDamMul, shieldDefAngle, atkReuseMul, reflectSkill*, cancelAdd, breathAdd/gainHpMul, valakasVuln/valakasPhysDmg and trait effect vulnerabilities) plus the unconsumed resist accumulator. Cross-link issues 330, 293, 287 and 297.

##### `stats.effect_stat_keys` - Effect stat keys accumulated from effect/equipment sources (crit and target/PvP/race/undead/vulnerability/resist subsets)

- Rule mapping: registry rule `stats.effect_stat_keys`
- Area: Stats, modifiers and caps
- In scope: yes
- Formula: pCritDamageMul = product(pCritDamageMul sources, default 1); pCritDamageAdd = sum(pCritDamageAdd sources, default 0); mCritRateMul = product(mCritRateMul sources, default 1); mCritRateAdd = sum(mCritRateAdd sources, default 0); target/PvP/race/undead/vulnerability/resist subset: for each multiplicative key k: value(k) = product of finite values from all sources (default 1); for each resistance key r: value(r) = sum of finite values from all sources (default 0); snapshot exposes pAtkUndeadMul, 7 race bonuses, 9 target vulnerabilities, 3 PvP multipliers and 13 resistance additions
- Model: No Lean model: f64 add/mul accumulation and source gating are tested-only; hit-crit.json audits the pinned skill/equipment/weapon data for the four crit keys and representative aggregates. No Lean model for the f64 key accumulation; damage-modifiers.json pins multiplication/addition and a full handled/unhandled key-domain census.
- C4 authority: C4 skill/item data and pre-cutover L2Solo JS EffectStats multiplier/add snapshot, Attack.prepareMeleeHit/prepareNpcMeleeHit/prepareSkillDamage and C4WeaponSA/C4EquipmentItemSkills parity reference; pre-cutover L2Solo JS EffectStats multiplier/add snapshot, C4WeaponSA, C4EquipmentItemSkills and NpcSkills as parity reference; L2J Lisvus stat keywords as public C4 reference
- Semantic owner: l2-hot-combat-core EffectStatModifiers/PlayerCombatStats + l2-server stat_sources and combat/skill/bot consumers + target/PvP/race/undead snapshot and NPC passive modifiers; row owner: m4-combat-crit
- Public citations: `l2solo-js-attack`, `l2solo-js-c4-weapon-sa`, `l2solo-js-cold-combat-profile`, `l2solo-js-effect-stats`, `l2solo-js-equipment-skills-data`, `l2solo-js-skill-rules-data`, `l2solo-js-weapon-sa-data`, `lisvus-formulas-combat`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/damage-modifiers.json`, `oracle-vectors/hit-crit.json`
- Rust implementation: pureCore: `crates/l2-hot-combat-core/src/damage_modifiers.rs::DamageModifierStats::attacker_bonus_mul`, `crates/l2-hot-combat-core/src/damage_modifiers.rs::DamageModifierStats::from_modifiers`, `crates/l2-hot-combat-core/src/damage_modifiers.rs::DamageModifierStats::target_vuln_mul`, `crates/l2-hot-combat-core/src/effects.rs::EffectStatModifiers::apply_stat`, `crates/l2-hot-combat-core/src/lib.rs::compute_player_combat_stats_with_effects`; runtime: `crates/l2-server/src/data_loader.rs::apply_npc_passive_damage_modifiers`, `crates/l2-server/src/game_server/bot_visibility.rs::tick_single_bot_retaliation`, `crates/l2-server/src/game_server/combat.rs::start_player_melee_swing`, `crates/l2-server/src/game_server/damage_modifiers.rs::npc_damage_modifiers`, `crates/l2-server/src/game_server/effects.rs::compute_modifiers`, `crates/l2-server/src/game_server/packets.rs::build_user_info_and_view_with_context`, `crates/l2-server/src/game_server/skills.rs::compute_skill_damage`, `crates/l2-server/src/game_server/stat_sources.rs::apply_equipment_item_skills`, `crates/l2-server/src/game_server/stat_sources.rs::apply_weapon_sa`, `crates/l2-server/src/game_server/stat_sources.rs::compute_stat_additions`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `crates/l2-items-core/src/equipment_skills_data.rs`, `crates/l2-skills-core/src/skill_rules_data.rs`, `data/Items/weapon_sa.json`, `src/GameServer/Actor/Attack.js`, `src/GameServer/Bot/Population/ColdCombatProfile.js`, `src/GameServer/Effects/EffectStats.js`, `src/GameServer/Items/C4WeaponSA.js`; symbols `add`, `criticalAnger`, `mCritRateAdd`, `mCritRateMul`, `multiplier`, `npcPassiveMultiplier`, `pCritDamageAdd`, `pCritDamageMul`, `prepareMeleeHit`, `prepareNpcMeleeHit`, `prepareSkillDamage`, `pvpMultiplier`
- Data audit: hit-crit.json (stats.effect_stat_keys vectors): data-audit-crit-stat-keys (skill pCritDamageAdd 193/312; 9 base pCritDamageMul skills plus 355/357/1348/1357 in SituationalStats only; 10 mCritRateMul skills; 0 mCritRateAdd skills; 13 equipment pCritDamageAdd items; 16 weapon_sa.json pCritDamageAdd entries = 2 unconditional inline + 14 minEnchantLevel-4 conditional; 4681 Critical Anger passive 3026 with +248 at HP > 12; residual flat mCritRate items 6657/6616 (skills 3557/3595)) and stat-aggregate vectors for Vicious Stance + Ring of Baium, Wild Magic + Prophecy of Water and add/mul combinations; crate tests also pin the runtime stat_sources values. damage-modifiers.json: multiplicative and additive accumulation vectors plus a data-audit-modifier-key-domain census of handled and unhandled modifier-family keys in data/Items/weapon_sa.json, crates/l2-items-core/src/equipment_skills_data.rs, crates/l2-items-core/src/armor_sets.rs and crates/l2-skills-core/src/skill_rules_data.rs (48 weapon SA occurrences each of pvpPhysDmg/pvpPhysSkillsDmg/pvpMagicalDmg; 68 equipment item skill occurrences each; 1 armor-set daggerWpnVuln; 1 skill-rule pvpMagicalDmg; target/race/vulnerability/resist occurrences listed per key; reflectDam is already handled by apply_stat and reported separately — 0 weapon SA, 3 equipment item skill, 1 armor-set and 14 skill-rule occurrences; unhandled armor-set keys include absorbDam/bleedVuln/breathAdd/cancelAdd/gainHpMul/paralyzeVuln/poisonVuln/rootVuln/sleepVuln/stunVuln; skill rules add valakasVuln/valakasPhysDmg; physicalDmg/magicalDmg do not occur in these sources). Only 6 of the 13 resist keys (bleed, poison, root, sleep, mental and stun) have a current data source; cancelResist and the six elemental resists are accumulated for the snapshot only. Core tests pin EffectStatModifiers accumulation and PlayerCombatStats snapshot exposure; stat_sources tests pin 6602 Demon Splinter - Focus pvp 1.05 and 6657 Necklace of Valakas fireVuln 0.85.
- Gap status: `partial` - Crit modifier keys pCritDamageMul/Add and mCritRateMul/Add are accumulated through the full stat snapshot and consumed by melee, blow, physical-skill and magic paths; bot melee Critical Anger is derived from the cached view equipped 4681 and bot HP. Skill base Stats and SituationalStats are separated in the audit (355/357/1348/1357 pCritDamageMul is situational only). The wider stat-key domain remains open in the D3 stats/modifiers row; flat item key mCritRate (items 6657/6616) is a documented residual. Tracked under issue 330, cross-link issue 293. Target/PvP/race/undead/weapon+element vulnerability and data-present trait resist keys are accumulated by EffectStatModifiers and exposed through PlayerCombatStats.damage_modifiers and NpcTemplate passive modifiers; remaining modifier-family keys (armor-set absorbDam/bleedVuln/breathAdd/cancelAdd/gainHpMul/paralyzeVuln/poisonVuln/rootVuln/sleepVuln/stunVuln, shieldDefAngle, absorbDamMul, atkReuseMul, flat mCritRate, reflectSkill*, cancelAdd and trait effect vulnerabilities, skill-rule valakasVuln/valakasPhysDmg) stay residual under https://github.com/TON14/L2Solo/issues/330 and the effect-land/shield/reflection slices; reflectDam is already handled by apply_stat. Only 6 of 13 resist keys have a current data source (cancelResist and the six elemental resists do not); cross-link https://github.com/TON14/L2Solo/issues/293.
- Issue: [#330](https://github.com/TON14/L2Solo/issues/330)

##### `D3.hit-crit-land-resist` - Hit, critical, land and resist rules

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Hit, critical, land and resist
- In scope: yes
- Formula: TBD: hit/critical/land/resist probability and bounds (accuracy, evasion, level difference, modifiers)
- Model: Planned: integer/rational probability and bound model.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-hot-combat-core / l2-combat-verified; row owner: lead
- Public citations: none - No citation yet; the owning discovery round adds public C4/Lisvus/Mobius/pre-cutover JS citations before rule registration.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: l2-hot-combat-core (hit_chance/position_context/crit helpers) and l2-combat-verified; crit/night paths wired in this slice.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Combat/HitRules.js, src/GameServer/Actor/Attack.js, src/GameServer/Actor/Generics/AttackExec.js, src/GameServer/Actor/Generics/ReceivedHit.js
- Data audit: hit-crit.json audits the BaseCritRate/mCritRateMul/crit-stat-key data; hit/land/resist data audits beyond these remain planned.
- Gap status: `planned` - Night hit penalty and the physical/skill/magic crit modifier wiring are closed in this slice; hit/crit residuals (situational crit, shield landing, effect land/resist, magic resist/lethal/cast-break) remain open under issue 330 and issue 293.
- Issue: [#330](https://github.com/TON14/L2Solo/issues/330)
- Plan: hit.night and the physical crit rules (crit.physical, crit.physical_skill, crit.magic) are registered with vectors and runtime tests; remaining work: hit.physical context/is_facing head=0 edge and cold-bot/expected-hit context policy, situational behind-target crit stats, shield block/perfect-block semantics, physical-skill shields, effect land/resist save-stat mapping/sources, and magic resist/lethal/cast-break rules. Cross-link issues 330, 293 and 287.

##### `hit.night` - Night hit-chance penalty (-10%) in hot combat position context

- Rule mapping: registry rule `hit.night`
- Area: Hit, critical, land and resist
- In scope: yes
- Formula: modifier = 100 + (zDiff > 50 ? 3 : zDiff < -50 ? -3 : 0) + (behind ? 10 : (!front ? 5 : 0)) + (night ? -10 : 0); rawPermille = (80 + 2*(accuracy - evasion)) * 10 * modifier / 100; chance = clamp(rawPermille, 200, 980) / 1000; hit = chance >= rng
- Model: No Lean model for this runtime context wiring; the hit-chance formula is f64/RNG tested-only (the integer [200,980] clamp helper has CombatLean.Proofs.clamp_hit_chance_spec).
- C4 authority: C4/L2J Lisvus calcHitMiss night -10 modifier > pre-cutover L2Solo JS Formulas.hitChance/Attack.positionContext/GameTime.isNight parity reference
- Semantic owner: l2-hot-combat-core position_context/hit_chance + l2-server hot melee/NPC/bot position context; row owner: m4-combat-crit
- Public citations: `l2solo-js-attack`, `l2solo-js-formulas`, `l2solo-js-game-time`, `l2solo-js-hit-rules`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/hit-crit.json`
- Rust implementation: pureCore: `crates/l2-hot-combat-core/src/lib.rs::hit_chance`, `crates/l2-hot-combat-core/src/lib.rs::position_context`; runtime: `crates/l2-server/src/game_server/stat_sources.rs::is_game_night_now`, `crates/l2-server/src/game_server/combat.rs::start_player_melee_swing`, `crates/l2-server/src/game_server/combat.rs::tick_single_npc_combat`, `crates/l2-server/src/game_server/bot_visibility.rs::tick_single_bot_retaliation`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Formulas.js`, `src/GameServer/Actor/Attack.js`, `src/GameServer/World/GameTime.js`; symbols `hitChance`, `positionContext`, `isNight`
- Data audit: hit-crit.json (hit.night vectors): day/night neutral, behind/side/front and z +/-60 combinations, upper/lower clamp and the 0.719/0.72/0.721 roll boundaries (0.72 is an inclusive hit; 0.721 is a true miss), cross-checked against real Formulas.hitChance. Hot tests force day and night and assert the same seed lands by day but misses at night.
- Gap status: `closed` - The night -10% penalty is applied at the three hot position_context call sites (player melee, NPC melee, hot bot melee) and covered by hit-crit.json plus deterministic runtime day/night tests for player normal melee and hot bot melee; NPC melee passes the same is_game_night_now into position_context and is inspection-only. Remaining hit/crit residuals (head=0 facing edge, cold-bot/expected-hit context policy) stay under hit.physical and issue 330; cross-link issue 293 for the hot-skill follow-up list.
- Issue: [#330](https://github.com/TON14/L2Solo/issues/330)

##### `crit.physical` - Physical critical branch: collective crit roll, pCritDamageMul/Add and Critical Anger 4681

- Rule mapping: registry rule `crit.physical`
- Area: Hit, critical, land and resist
- In scope: yes
- Formula: collectiveCritRate = clamp(DEX_mod * weaponCrit * pCritRateMul + pCritRateAdd, 0, 500); roll when collectiveCritRate > rng*1000; critDamage = 2*max(0,critDamageMul)*(70*(pAtk*shot + skillPower)/pDef) + (critDamageAdd + anger)*70/pDef; anger = (weapon == 4681 && hp > 12) ? 248 : 0 only on a critical normal player or hot bot melee hit (not NPC melee or a perfect block); blowDamage = 70*(max(0,critDamageMul)*(pAtk*shot + power) + critDamageAdd*6.5)/max(1,pDef) + max(0,pAtkRnd)*spread
- Model: No Lean model: f64 crit-rate/crit-damage arithmetic and RNG rolls are pinned by hit-crit.json and hot runtime tests; the integer [0,500] crit clamp helper is covered by C4Lean.Proofs.clamp_crit_rate_spec only.
- C4 authority: C4/L2J Lisvus calcCrit/calcPhysDam/calcBlowDamage > pre-cutover L2Solo JS Formulas.calcMeleeDamage/calcBlowDamage, HitRules.melee, Attack.prepareMeleeHit/prepareNpcMeleeHit and C4WeaponSA.criticalAnger parity reference
- Semantic owner: l2-hot-combat-core melee/blow formulas + l2-server player/NPC/bot melee callers; row owner: m4-combat-crit
- Public citations: `l2solo-js-attack`, `l2solo-js-c4-weapon-sa`, `l2solo-js-equipment-skills-data`, `l2solo-js-formulas`, `l2solo-js-hit-rules`, `l2solo-js-skill-rules-data`, `l2solo-js-weapon-sa-data`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/hit-crit.json`
- Rust implementation: pureCore: `crates/l2-hot-combat-core/src/lib.rs::roll_critical`, `crates/l2-hot-combat-core/src/lib.rs::calc_melee_damage`, `crates/l2-hot-combat-core/src/lib.rs::calc_blow_damage`, `crates/l2-hot-combat-core/src/lib.rs::critical_anger_add`, `crates/l2-hot-combat-core/src/lib.rs::resolve_melee_hit`, `crates/l2-hot-combat-core/src/lib.rs::compute_player_combat_stats_with_effects`; runtime: `crates/l2-server/src/game_server/combat.rs::start_player_melee_swing`, `crates/l2-server/src/game_server/combat.rs::tick_single_npc_combat`, `crates/l2-server/src/game_server/bot_visibility.rs::tick_single_bot_retaliation`, `crates/l2-server/src/game_server/packets.rs::build_user_info_and_view_with_context`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Formulas.js`, `src/GameServer/Combat/HitRules.js`, `src/GameServer/Actor/Attack.js`, `src/GameServer/Items/C4WeaponSA.js`, `data/Items/weapon_sa.json`; symbols `calcMeleeDamage`, `calcBlowDamage`, `rollCritical`, `melee`, `prepareMeleeHit`, `prepareNpcMeleeHit`, `criticalAnger`
- Data audit: hit-crit.json (crit.physical vectors): collective crit-rate composition/cap, roll boundaries, melee crit damage with Vicious Stance 312 (+609), Ring of Baium 6658 (x1.15), SA Critical Damage 194.1, Critical Anger 4681 at HP 13/12 and other weapons, non-crit/blocked-by-critical conditions, blow crit damage and blow skill crit, cross-checked against real Formulas and HitRules; hot tests drive Vicious Stance, Ring of Baium, SA Critical Damage and Stormbringer player melee, and bot tests cover cached-view crit stats plus 4681 Critical Anger from the cached weapon/HP; core tests cover shield-succeed Critical Anger and perfect-block suppression.
- Gap status: `partial` - Melee/NPC/bot crit-damage stats and player+hot-bot Critical Anger damage add are wired and tested (NPC melee passes no anger; bot tests inject cached view fields directly); situational behind-target crit stats and Critical Anger HP drain/on-crit procs remain open and are tracked under issue 330 (cross-link issue 293); target/PvP/weapon/undead/race damage multipliers are wired by the stacked D3a target/PvP slice (`damage.target_modifiers`, `pvp.damage_multiplier`), and soulshot flags by the D3b shot slice. The rule stays tested-only for f64 crit-rate/crit-damage arithmetic and RNG.
- Issue: [#330](https://github.com/TON14/L2Solo/issues/330)

##### `crit.physical_skill` - Physical skill and blow critical rate, roll and post-round double damage

- Rule mapping: registry rule `crit.physical_skill`
- Area: Hit, critical, land and resist
- In scope: yes
- Formula: rate = baseCritRate > 0 ? baseCritRate * 10 * STR_mod(max(1, round(str))) : 0; critical = rate > 0 && rate > rng*1000; damage = critical ? round(formula * modifier) * 2 : round(formula * modifier)
- Model: No Lean model: f64 rate formula and RNG roll are tested-only; hit-crit.json pins rate/roll/damage doubling and a data audit of all BaseCritRate skills, and hot runtime tests cast Shock Blast 361 and Spoil Crush 348 with deterministic crit/non-crit seeds.
- C4 authority: C4 skill BaseCritRate data and L2J Lisvus calcCrit-for-skills shape > pre-cutover L2Solo JS HitRules.physicalSkillCritRate/physicalSkill and Attack.prepareSkillDamage parity reference
- Semantic owner: l2-hot-combat-core physical_skill_crit_rate + l2-server physical skill/blow/charge-spender damage paths; row owner: m4-combat-crit
- Public citations: `l2solo-js-attack`, `l2solo-js-formulas`, `l2solo-js-hit-rules`, `l2solo-js-skill-rules-data`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/hit-crit.json`
- Rust implementation: pureCore: `crates/l2-hot-combat-core/src/lib.rs::physical_skill_crit_rate`, `crates/l2-hot-combat-core/src/lib.rs::roll_physical_skill_crit`, `crates/l2-hot-combat-core/src/lib.rs::roll_critical`, `crates/l2-hot-combat-core/src/lib.rs::calc_melee_damage`; runtime: `crates/l2-server/src/game_server/skills.rs::handle_skill_use_request`, `crates/l2-server/src/game_server/skills.rs::compute_skill_damage`, `crates/l2-server/src/game_server/blow_skills.rs::apply_blow_damage`, `crates/l2-server/src/game_server/blow_skills.rs::apply_charge_spender_damage`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Combat/HitRules.js`, `src/GameServer/Actor/Attack.js`, `crates/l2-skills-core/src/skill_rules_data.rs`, `src/GameServer/Formulas.js`; symbols `physicalSkillCritRate`, `physicalSkill`, `prepareSkillDamage`, `BaseCritRate`, `rollCritical`
- Data audit: hit-crit.json (crit.physical_skill vectors): BaseCritRate 15 x STR 0/1/20/20.6/30/40/60/99 and negative/fractional STR, zero/negative base, roll boundaries at 0.1799/0.18, non-blow and blow post-round doubling, and data-audit-base-crit-rate-skills (6 skills at 15, 0 blow skills). Hot tests assert base_crit_rate loading and crit/non-crit damage for Shock Blast 361 and Spoil Crush 348.
- Gap status: `partial` - Physical skill and blow critical rolls are wired through skills.rs and blow_skills.rs with BaseCritRate loaded from data; 6 current data skills carry 15, no current blow skill carries a rate. Shield/perfect-block and shieldDefAngle handling in physical-skill resolution remain open in the shield slice (issue 330, cross-link issue 293); target/PvP modifiers and soulshot flags are wired by the stacked D3a target/PvP and D3b shot slices (`damage.target_modifiers`, `pvp.damage_multiplier`, `shot.*`).
- Issue: [#293](https://github.com/TON14/L2Solo/issues/293)

##### `crit.magic` - Magic critical rate/roll with mCritRateMul/Add and x4 damage

- Rule mapping: registry rule `crit.magic`
- Area: Hit, critical, land and resist
- In scope: yes
- Formula: magicCritRate = clamp(8 * (weapon ? WIT_mod : 1) * mCritRateMul + mCritRateAdd, 0, 300); critical = magicCritRate > rng*1000; magicDamage = magicCritical ? 4 * (91 * sqrt(mAtk * shot) * max(0, power) / max(1, mDef)) : (91 * sqrt(mAtk * shot) * max(0, power) / max(1, mDef))
- Model: No Lean model for the f64/RNG runtime path; hit-crit.json pins rate composition with WIT/weapon, mCritRateMul/Add and cap 300, roll boundaries, x4 damage and a data audit of the 10 mCritRateMul skills.
- C4 authority: C4/L2J Lisvus CharStat.getMCriticalHit/FuncMAtkCritical max 300 > pre-cutover L2Solo JS Formulas.magicCriticalRate/HitRules.magicSkill/Attack.prepareSkillDamage parity reference
- Semantic owner: l2-hot-combat-core magic_critical_rate/resolve_magic_skill_hit + l2-server hot skill and bot magic callers; row owner: m4-combat-crit
- Public citations: `l2solo-js-attack`, `l2solo-js-equipment-skills-data`, `l2solo-js-formulas`, `l2solo-js-hit-rules`, `l2solo-js-skill-rules-data`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/hit-crit.json`
- Rust implementation: pureCore: `crates/l2-hot-combat-core/src/lib.rs::magic_critical_rate`, `crates/l2-hot-combat-core/src/lib.rs::roll_critical`, `crates/l2-hot-combat-core/src/lib.rs::calc_magic_damage`, `crates/l2-hot-combat-core/src/lib.rs::resolve_magic_skill_hit`, `crates/l2-hot-combat-core/src/lib.rs::compute_player_combat_stats_with_effects`; runtime: `crates/l2-server/src/game_server/skills.rs::compute_skill_damage`, `crates/l2-server/src/game_server/bot_visibility.rs::tick_single_bot_retaliation`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Formulas.js`, `src/GameServer/Actor/Attack.js`, `src/GameServer/Combat/HitRules.js`, `crates/l2-skills-core/src/skill_rules_data.rs`; symbols `magicCriticalRate`, `prepareSkillDamage`, `magicSkill`, `mCritRateMul`, `mCritRateAdd`
- Data audit: hit-crit.json (crit.magic vectors): unarmed/armed base rates, WIT 20/30/40/99, Wild Magic x4, Curse of Abyss x0.7, add 10/-100, multiplier/add caps, roll boundaries 0.007/0.008 and 0.031/0.032, x4 magic damage, data-audit-mcrit-rate-skills (10 mCritRateMul skills, 0 mCritRateAdd) and data-audit-crit-stat-keys residual flat mCritRate items; hot test casts Wild Magic 1303 lvl 2 then Wind Strike 1177 and proves the same seed crits at x4 but not at x1.
- Gap status: `partial` - mCritRateMul/Add are read from the full stat snapshot in hot skills and bot magic; x4 damage is unchanged and tested. Residual: flat equipment item key mCritRate is dropped (items 6657/6616, skills 3557/3595), and magic resist/order divergences are separate; tracked under issue 330.
- Issue: [#330](https://github.com/TON14/L2Solo/issues/330)

##### `D3.physical-magic-blow-overhit` - Physical, magic, blow and overhit damage

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Physical, magic, blow and overhit damage
- In scope: yes
- Formula: physical/magic/blow/overhit damage formulas and caps. Registered subset: target weapon/element/race/undead modifiers (damage.target_modifiers); full formula/cap model remains open.
- Model: Planned: integer/rational damage formula and cap model; damage.target_modifiers is registered as tested-only with matrix/data vectors and runtime tests.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-hot-combat-core / l2-combat-verified; row owner: lead
- Public citations: none - No citation yet; the owning discovery round adds public C4/Lisvus/Mobius/pre-cutover JS citations before rule registration.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: l2-hot-combat-core and l2-combat-verified damage paths; crit modifiers and Critical Anger wired in this slice; target/PvP/race/undead modifiers wired via damage_modifiers and melee/skill/blow/bot call sites.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Combat/HitRules.js, src/GameServer/Actor/Attack.js, src/GameServer/Actor/Generics/AttackExec.js, src/GameServer/Skills/C4SkillRules.js
- Data audit: hit-crit.json audits crit modifier sources; damage-modifiers.json audits target modifier matrix, loaded-NPC passives and runtime vectors; full C4 damage constants/SA contributions and overhit data audits remain planned.
- Gap status: `partial` - Crit damage modifiers, Critical Anger and target/PvP/race/undead/weapon+element damage modifiers are wired; shield/reflect/absorb/situational modifiers, cold expected-damage parity and NPC-melee runtime coverage remain open under issue 330/293.
- Issue: [#330](https://github.com/TON14/L2Solo/issues/330)
- Cross domains: D1
- Plan: Physical/blow/magic formulas, crit modifiers, and target/PvP/race/undead/weapon+element modifiers are wired (crit.*, pvp.damage_multiplier, damage.target_modifiers); remaining work: shield/NPC shield/shieldDefAngle handling in physical skills, melee reflection/absorb, non-blow physical-skill shield/perfect-block, overhit edge rails, situational crit/behind multipliers, cold expected-damage parity, and reference divergences R-D3a-1..5. Cross-link issues 330, 293, 288 and 287.

##### `D3.skills-effects-summons` - Skills, effects and summons

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Skills, effects and summons
- In scope: yes
- Formula: TBD: skill effect timing, land/DoT/CC, buff/debuff state, summon/servitor combat and requirements
- Model: Planned: rule-level effect state and timing model.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-skills-core / l2-hot-combat-core; row owner: lead
- Public citations: none - No citation yet; the owning discovery round adds public C4/Lisvus/Mobius/pre-cutover JS citations before rule registration.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: Discovery target: crates/l2-skills-core, l2-hot-combat-core and l2-server skill paths; issue 293 hot-skill gaps.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Skills/C4SkillRules.js, src/GameServer/Skills/C4SkillEffects.js, src/GameServer/Effects/BuffCatalog.js, src/GameServer/Effects/EffectStore.js, src/GameServer/Actor/Generics/SkillExec.js, src/GameServer/Npc/NpcSkills.js, src/GameServer/Npc/SummonControl.js
- Data audit: Planned: audit C4 skill/effect data and durations/requirements.
- Gap status: `planned`
- Issue: [#293](https://github.com/TON14/L2Solo/issues/293)
- Cross domains: D4
- Plan: Inventory skill effect timing, land/DoT/CC, buff/debuff state, summon/servitor combat rules and requirements; issue 293 lists hot-skill gaps (player heal/fear/confusion, DoT persistence); add invariant models and vectors.

##### `D3.soulshots-spiritshots` - Soulshots and spiritshots residual gaps (cost modifiers, heal boost and non-player shots)

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Soulshots and spiritshots
- In scope: yes
- Formula: Residual D3b gaps: weapon SA Cheap Shot/Miser shot-cost RNG modifiers; heal x1.3/x1.5 application in hot heal execution (S2); pet/NPC and cold-bot shot supply accounting. Implemented S1 catalog/compatibility, load/consume state machine and combat multipliers are registered as shot.* rules.
- Model: Residual shot cost-modifier and non-player shot models; C4Spec/Shots.lean proves the implemented catalog, compatibility, load/consume and multiplier models.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server hot combat/skills + cold combat shot supply (residual); row owner: d3b-shots
- Public citations: `l2solo-js-attack`, `l2solo-js-auto-soulshot`, `l2solo-js-backpack`, `l2solo-js-c4-skill-effects`, `l2solo-js-formulas`, `l2solo-js-hit-rules`, `l2solo-js-response-index`, `l2solo-js-shot-stock`, `lisvus-formulas-combat`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - The implemented shot.* S1 slice is pinned by oracle-vectors/shots.json (134 vectors). The residual cost-modifier, heal-execution and non-player shot gaps have no vectors yet; add them with the B4/S2/issue 293 follow-ups.
- Rust implementation: Residual: l2-server weapon_sa cheapShot/miser loader and shot cost RNG use, hot heal execution (S2), pet/NPC and cold shot supply; the S1 hot shot paths are registered under the three shot.* rules.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Items/C4WeaponSA.js, src/GameServer/Actor/Attack.js, src/GameServer/Skills/C4SkillEffects.js, src/GameServer/Inventory/ShotStock.js, src/GameServer/Bot/Population/ColdCombatProfile.js, src/GameServer/Cold/ShotConsumption.js
- Data audit: Planned: weapon_sa.json cheapShot(6)/miser(5) cost data, heal skill shot-boost data and cold shot supply plans; the 862-weapon etc.soulshot/etc.spiritshot audit is in oracle-vectors/shots.json.
- Gap status: `open`
- Issue: [#293](https://github.com/TON14/L2Solo/issues/293)
- Plan: Implement weapon SA Cheap Shot/Miser cost modifiers as shot.cost_modifiers (B4, issue 331), hot heal x1.3/x1.5 execution in S2 (issue 293 item 1), and pet/NPC/cold-bot shot supply accounting (issue 293 D3b-15); add vectors/tests and register residual rules.

##### `shot.item_grade_compatibility` - C4 shot grade tables, weapon compatibility and action shot selection

- Rule mapping: registry rule `shot.item_grade_compatibility`
- Area: Soulshots and spiritshots
- In scope: yes
- Formula: shotIdFor(kind, normalizeRank(rank)) with fallback none; isCompatible(kind, id, rank) = id = shotIdFor(kind, rank) or (rank = none and id = beginnerId(kind)); actionShotKind(magic, ssBoost) = spiritshot if magic else (soulshot if ssBoost > 0 else none); soulshotAttackFlags = HITFLAG_USESS(0x10) | grade(rank) when used else 0; weaponCost(kind) = etc.soulshot for soulshot, etc.spiritshot for spiritshot/blessed (0 when unarmed).
- Model: C4Spec/Shots.lean exact integer/rational catalog, compatibility, action selection, weapon-cost and grade-flag model; runtime rank/data lookup and item ids tested-only.
- C4 authority: C4 item/shot grade tables and auto-shot behavior > L2J Lisvus Formulas > pre-cutover L2Solo JS reference; weapon per-action counts from data/Items/Weapons
- Semantic owner: l2-hot-combat-core shot tables + l2-server auto/manual shot loading (C4Spec model); row owner: d3b-shots
- Public citations: `l2solo-js-attack`, `l2solo-js-auto-soulshot`, `l2solo-js-backpack`, `l2solo-js-c4-beginner-shots`, `l2solo-js-c4-skill-effects`, `l2solo-js-formulas`, `l2solo-js-hit-rules`, `l2solo-js-response-index`, `l2solo-js-shot-stock`, `lisvus-formulas-combat`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Shots.lean`; status `proven`; theorems `C4Spec.Proofs.Shots.shotIdFor_known_values`, `C4Spec.Proofs.Shots.parseRank_known_values`, `C4Spec.Proofs.Shots.weaponShotCost_known_values`, `C4Spec.Proofs.Shots.compatible_exact_grade`, `C4Spec.Proofs.Shots.compatible_cases`, `C4Spec.Proofs.Shots.actionShotKind_known`, `C4Spec.Proofs.Shots.soulshotAttackFlags_known`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/shots.json`
- Rust implementation: pureCore: `crates/l2-hot-combat-core/src/shots.rs::ShotKind::from_item_id`, `crates/l2-hot-combat-core/src/shots.rs::is_compatible`, `crates/l2-hot-combat-core/src/shots.rs::action_shot_kind`, `crates/l2-hot-combat-core/src/shots.rs::weapon_shot_cost`, `crates/l2-hot-combat-core/src/shots.rs::shot_grade_flag`, `crates/l2-hot-combat-core/src/shots.rs::soulshot_attack_flags`; runtime: `crates/l2-server/src/game_server/shots.rs::actor_weapon_rank`, `crates/l2-server/src/game_server/shots.rs::actor_weapon_grade_flag`, `crates/l2-server/src/game_server/shots.rs::shot_item_skill_id`, `crates/l2-server/src/game_server/client_requests.rs::on_auto_soul_shot`, `crates/l2-server/src/game_server/combat.rs::start_player_melee_swing`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Actor/Attack.js`, `src/GameServer/Actor/Backpack.js`, `src/GameServer/Combat/HitRules.js`, `src/GameServer/Formulas.js`, `src/GameServer/Inventory/ShotStock.js`, `src/GameServer/Network/Request/AutoSoulShot.js`, `src/GameServer/Network/Response/index.js`, `src/GameServer/Skills/C4SkillEffects.js`; symbols `BLESSED_SPIRITSHOT_BY_RANK`, `SOULSHOT_BY_RANK`, `SPIRITSHOT_BY_RANK`, `actionShotKind`, `isCompatibleWithActor`, `kindForSelfId`, `planForKind`, `shotChargeInfo`, `soulshotFlags`, `weaponPlan`
- Data audit: Weapon scan in oracle-vectors/shots.json provenance: 862 weapon rows across data/Items/Weapons files (soulshot counts 1:360, 2:251, 3:217, 6:6, 7:4, 8:13, 9:5, 10:6; spiritshot 1:379, 2:263, 3:220; ranks none 137, d 122, c 304, b 146, a 100, s 53; every weapon has cost >= 1 for both kinds). Representative rows Long Sword 2 (none, 2/2), Bastard Sword 69 (d, 2/2), Dagger 10 (none, 1/1), Squire's Sword 2369 (none, 1/1), Apprentice's Wand 6 (none, 1/1), Heavy Sword 5285 (d, 2/2), Hunting Bow 271 (none, 6/2) and Eminence Bow - Cheap Shot 4824 (c, 10/3).
- Gap status: `closed` - Registration, compatibility, action selection, weapon per-action cost and player attack grade flags are implemented and tested (auto enable, manual use, melee hit/miss, D-grade flag, incompatible grade). Miser/Cheap Shot cost modifiers are tracked separately as shot.cost_modifiers (B4, open gap under issue 331).
- Issue: [#331](https://github.com/TON14/L2Solo/issues/331)

##### `shot.loading_consumption` - Hot shot load, first charge, attack/cast reload and discharge state machine

- Rule mapping: registry rule `shot.loading_consumption`
- Area: Soulshots and spiritshots
- In scope: yes
- Formula: charge(kind, owned, cost, loaded) succeeds iff !loaded.isLoaded(kind) and cost > 0 and owned >= cost; then consumed = cost and loaded.setLoaded(kind) (spiritshot sets spiritshot + blessed=false; blessed sets spiritshot + blessed=true; soulshot sets soulshot). melee: swung = loaded.soulshot, used = landed and swung, discharge = swung, cleared soulshot after swing end. cast: at begin, charge auto shot for actionShotKind(magic, ssBoost); at landing, clearForCast(magic) (magic clears spiritshot+blessed, physical clears soulshot). relogin resets loaded flags and auto toggles; item counts remain in SQLite.
- Model: C4Spec/Shots.lean LoadedShots/tryCharge/meleeSwing state machine; runtime item-stack mutation, packet ordering and relogin reset tested-only.
- C4 authority: pre-cutover L2Solo JS shot load/consume lifecycle > L2J Lisvus Formulas > C4 auto-shot behavior; exact-rational C4Spec state machine
- Semantic owner: l2-server hot session shot state + l2-hot-combat-core charge/discharge rules (C4Spec model); row owner: d3b-shots
- Public citations: `l2solo-js-attack`, `l2solo-js-auto-soulshot`, `l2solo-js-backpack`, `l2solo-js-c4-beginner-shots`, `l2solo-js-c4-skill-effects`, `l2solo-js-formulas`, `l2solo-js-hit-rules`, `l2solo-js-response-index`, `l2solo-js-shot-stock`, `lisvus-formulas-combat`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Shots.lean`; status `proven`; theorems `C4Spec.Proofs.Shots.tryCharge_first_charge`, `C4Spec.Proofs.Shots.tryCharge_already_loaded`, `C4Spec.Proofs.Shots.tryCharge_insufficient`, `C4Spec.Proofs.Shots.tryCharge_zero_cost`, `C4Spec.Proofs.Shots.tryCharge_blessed`, `C4Spec.Proofs.Shots.tryCharge_soulshot_state`, `C4Spec.Proofs.Shots.tryCharge_consumed_le_owned`, `C4Spec.Proofs.Shots.tryCharge_charged_implies_loaded`, `C4Spec.Proofs.Shots.tryCharge_not_charged_consumed_zero`, `C4Spec.Proofs.Shots.tryCharge_not_charged_preserves_state`, `C4Spec.Proofs.Shots.tryCharge_already_loaded_preserves`, `C4Spec.Proofs.Shots.meleeSwing_miss_discharges`, `C4Spec.Proofs.Shots.meleeSwing_hit_uses`, `C4Spec.Proofs.Shots.meleeSwing_used_implies`, `C4Spec.Proofs.Shots.meleeSwing_no_soulshot`, `C4Spec.Proofs.Shots.meleeSwing_preserves_spiritshot`, `C4Spec.Proofs.Shots.clearForCast_magic`, `C4Spec.Proofs.Shots.clearForCast_physical`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/shots.json`
- Rust implementation: pureCore: `crates/l2-hot-combat-core/src/shots.rs::try_charge_shot`, `crates/l2-hot-combat-core/src/shots.rs::LoadedShots::clear_for_cast`, `crates/l2-hot-combat-core/src/shots.rs::melee_swung_with_soulshot`, `crates/l2-hot-combat-core/src/shots.rs::melee_used_soulshot`, `crates/l2-hot-combat-core/src/shots.rs::finish_melee_swing`; runtime: `crates/l2-server/src/game_server/shots.rs::try_load_shot`, `crates/l2-server/src/game_server/shots.rs::charge_first_shot`, `crates/l2-server/src/game_server/shots.rs::charge_shot_for_skill`, `crates/l2-server/src/game_server/shots.rs::charge_soulshot_for_swing`, `crates/l2-server/src/game_server/shots.rs::clear_loaded_shot_for_cast`, `crates/l2-server/src/game_server/shots.rs::finish_melee_soulshot`, `crates/l2-server/src/game_server/client_requests.rs::on_auto_soul_shot`, `crates/l2-server/src/game_server/items.rs::on_use_item`, `crates/l2-server/src/game_server/combat.rs::start_player_melee_swing`, `crates/l2-server/src/game_server/skills.rs::begin_skill_cast`, `crates/l2-server/src/game_server/skills.rs::tick_player_skill_cast`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Actor/Attack.js`, `src/GameServer/Actor/Backpack.js`, `src/GameServer/Combat/HitRules.js`, `src/GameServer/Formulas.js`, `src/GameServer/Inventory/ShotStock.js`, `src/GameServer/Network/Request/AutoSoulShot.js`, `src/GameServer/Network/Response/index.js`, `src/GameServer/Skills/C4SkillEffects.js`; symbols `actionShotKind`, `autoSoulShot`, `beginRemoteCast`, `broadcastShotCharge`, `chargeFirstShot`, `chargeShotForSkill`, `clearLoadedShot`, `consumeSoulshot`, `consumeSpiritshot`, `deleteItem`, `meleeHit`, `shotChargeInfo`, `useItem`
- Data audit: State-machine vectors in oracle-vectors/shots.json (load/charge, melee hit/miss discharge, cast clear) include the pre-cutover JS test fixtures (first charge 10 with cost 2 -> 8, low stack 2 with cost 3 unchanged, zero cost no charge, beginner 2 with cost 1 -> 1, spirit 4 with cost 2 -> 2, blessed 3 with cost 1 -> 1); l2-server integration tests cover auto enable, manual UseItem, melee hit/miss/grade flags, Power Strike, Mortal Blow, Wind Strike, resisted Poison and relogin.
- Gap status: `partial` - Player hot loading/consumption is implemented for auto enable (first charge), manual UseItem, melee reload/discharge, physical and magic skill reload, resisted/missed landing clear, insufficient/zero-cost/wrong-grade no-charge and relogin reset. A charge-spender landing rejected for missing charges ends the cast without clearing a loaded soulshot, matching pre-cutover JS (tested by hot_charge_spender_uses_loaded_soulshot_and_charge_failure_keeps_it). Remaining: Miser/Cheap Shot cost modifiers belong to shot.cost_modifiers (B4 open gap, issue 331); pet/NPC soulshot loading and cold-bot shot supply are outside this hot player slice (issue 293); auto-shot set selection is deterministic ascending id rather than JS Set insertion order.
- Issue: [#331](https://github.com/TON14/L2Solo/issues/331)

##### `shot.damage_heal_multipliers` - Soulshot/spiritshot combat multipliers, cast time and effect-land shot modifier

- Rule mapping: registry rule `shot.damage_heal_multipliers`
- Area: Soulshots and spiritshots
- In scope: yes
- Formula: boostedPAtk = pAtk * (soulshot ? 2 : 1); boostedMAtk = mAtk * (blessedSpiritshot ? 4 : (spiritshot ? 2 : 1)); boostedHeal = power * (blessedSpiritshot ? 3/2 : (spiritshot ? 13/10 : 1)); effectLandModifier = blessedSpiritshot ? 200 : ((spiritshot or soulshot) ? 150 : 100); hitTime = magic and spiritshot ? floor(remoteAtkTime * 0.70) : remoteAtkTime (base >= 500 ms keeps max(500, hitTime)); coolTime = magic and spiritshot ? floor(floor(baseCool * 333 / speed) * 0.70) : floor(baseCool * 333 / speed); attackFlags = usedSoulshot ? 0x10 | grade : 0.
- Model: C4Spec/Shots.lean exact rational P.Atk/M.Atk/heal/effect-land/cast-time multipliers; runtime f64 evaluation order and floor boundaries tested-only.
- C4 authority: C4/Lisvus Formulas and HitRules shot multipliers > pre-cutover L2Solo JS Formulas.js/Attack.js/HitRules.js/Response index
- Semantic owner: l2-hot-combat-core shot multipliers + l2-server melee/blow/skill/effect-land call sites (C4Spec model); row owner: d3b-shots
- Public citations: `l2solo-js-attack`, `l2solo-js-auto-soulshot`, `l2solo-js-backpack`, `l2solo-js-c4-beginner-shots`, `l2solo-js-c4-skill-effects`, `l2solo-js-formulas`, `l2solo-js-hit-rules`, `l2solo-js-response-index`, `l2solo-js-shot-stock`, `lisvus-formulas-combat`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Shots.lean`; status `proven`; theorems `C4Spec.Proofs.Shots.meleePAtkMul_known`, `C4Spec.Proofs.Shots.magicMAtkMul_known`, `C4Spec.Proofs.Shots.healPowerMul_known`, `C4Spec.Proofs.Shots.effectLandModifier_known`, `C4Spec.Proofs.Shots.castTimeMul_known`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/shots.json`
- Rust implementation: pureCore: `crates/l2-hot-combat-core/src/shots.rs::melee_p_atk_multiplier`, `crates/l2-hot-combat-core/src/shots.rs::magic_m_atk_multiplier`, `crates/l2-hot-combat-core/src/shots.rs::heal_power_multiplier`, `crates/l2-hot-combat-core/src/shots.rs::effect_land_shot_modifier`, `crates/l2-hot-combat-core/src/shots.rs::cast_time_spiritshot_multiplier`, `crates/l2-hot-combat-core/src/lib.rs::calc_melee_damage`, `crates/l2-hot-combat-core/src/lib.rs::calc_blow_damage`, `crates/l2-hot-combat-core/src/lib.rs::calc_magic_damage`, `crates/l2-hot-combat-core/src/lib.rs::calc_skill_hit_time`; runtime: `crates/l2-server/src/game_server/combat.rs::start_player_melee_swing`, `crates/l2-server/src/game_server/blow_skills.rs::apply_blow_damage`, `crates/l2-server/src/game_server/blow_skills.rs::apply_charge_spender_damage`, `crates/l2-server/src/game_server/skills.rs::begin_skill_cast`, `crates/l2-server/src/game_server/skills.rs::compute_skill_damage`, `crates/l2-server/src/game_server/skills.rs::tick_player_skill_cast`, `crates/l2-server/src/game_server/effects.rs::roll_effect_land`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Actor/Attack.js`, `src/GameServer/Actor/Backpack.js`, `src/GameServer/Combat/HitRules.js`, `src/GameServer/Formulas.js`, `src/GameServer/Inventory/ShotStock.js`, `src/GameServer/Network/Request/AutoSoulShot.js`, `src/GameServer/Network/Response/index.js`, `src/GameServer/Skills/C4SkillEffects.js`; symbols `calcBlowDamage`, `calcHealAmount`, `calcMagicDamage`, `calcMeleeDamage`, `calcSkillHitTime`, `calculatedSkillCoolTime`, `calculatedSkillHitTime`, `effectLandChance`, `prepareSkillDamage`, `shotBoostsHeal`, `soulshotFlags`
- Data audit: Multiplier vectors in oracle-vectors/shots.json are cross-checked against real pre-cutover Formulas.js: melee P.Atk x2 (100/0/100 -> 70/140), blow 500/0/70/1000 rng 0 -> 1500/2000 (JS shot-multiplier test), magic mAtk 100 power 10 mDef 50 -> 182/257.3868683519033/364, heal 100 -> 100/130/150 (JS shot-multiplier test), cast hit time 4000@333 -> 3999.9999999999995/2799 and lower-bound/static cases. Effect-land modifier 100/150/150/200 and cooldown floor(scaled*0.70) are reference-formula vectors from HitRules.js and Attack.calculatedSkillCoolTime; runtime integration covers Wind Strike (spiritshot damage + cast time), Power Strike/Mortal Blow/Sonic Blaster loaded-shot damage, a level-1 Poison roll between plain and shot effect-land chances, and the cooldown branch via a direct magic nextActionAttack semantic.
- Gap status: `partial` - Wired and tested for player melee (including D-grade attack flags), Power Strike, Mortal Blow, Sonic Blaster charge-spender damage, Wind Strike magic damage, spiritshot cast hit time, effect-land 150/200 distinguish (level-1 Poison roll between plain and shot chances) and the spiritshot next-action cooldown 0.70 branch (driven by a direct magic nextActionAttack semantic in skills.rs because no current C4 skill data has a positive magic cooldown; positive rows are physical and magic 279 has 0). Resisted Poison clears the shot; a charge-spender landing failure for missing charges keeps the loaded shot as JS does. Remaining: hot heal execution and its 1.3/1.5 boost land in S2 (issue 293 item 1); pet/NPC shot use is outside this slice; the effect-land modifier is also pinned by reference-formula vectors because the pre-cutover C4RulesNative addon is not loadable in the generator cross-check.
- Issue: [#331](https://github.com/TON14/L2Solo/issues/331)

##### `D3.regen` - HP/MP/CP regeneration

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: HP/MP/CP regeneration
- In scope: yes
- Formula: TBD: HP/MP/CP regen tick formulas (revitalize/level/CON-MEN/effects/grade/weight, sit/stand, hall/castle multipliers)
- Model: Planned: integer/rational regen tick and bound model.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-stat-core / l2-server regen paths; row owner: lead
- Public citations: none - No citation yet; the owning discovery round adds public C4/Lisvus/Mobius/pre-cutover JS citations before rule registration.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: Discovery target: l2-stat-core and l2-server regen tick paths; issue 297 hall/castle recovery residual.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Actor/Generics/Posture.js, src/GameServer/Automation.js, src/GameServer/Actor/CharacterStatus.js
- Data audit: Planned: audit C4 regen constants and stat multipliers.
- Gap status: `planned`
- Issue: [#297](https://github.com/TON14/L2Solo/issues/297)
- Plan: Model regen tick formulas and bounds; issue 297 tracks hall/castle recovery multipliers and tick residuals; add vectors and register rule ids.

##### `D3.weight-penalty` - Weight penalty

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Weight penalty
- In scope: yes
- Formula: TBD: weight/load thresholds and effects on movement/attack speed and regen
- Model: Planned: threshold and multiplier invariant model.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-stat-core / l2-items-core; row owner: lead
- Public citations: none - No citation yet; the owning discovery round adds public C4/Lisvus/Mobius/pre-cutover JS citations before rule registration.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: Discovery target: l2-stat-core and l2-server weight/load paths (weight penalty landed under issue 268).
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Items/C4WeightPenalty.js, src/GameServer/Inventory/InventoryLimits.js, src/GameServer/Actor/Generics/CalculateStats.js
- Data audit: Planned: audit weight/load thresholds and multipliers.
- Gap status: `planned`
- Issue: [#287](https://github.com/TON14/L2Solo/issues/287)
- Plan: Model weight/load penalty thresholds and effects; issue 297 records weight edge coverage; add vectors and register rule ids.

##### `D3.weapons-armor-sa` - Weapons, armor and Special Abilities

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Weapons, armor and Special Abilities
- In scope: yes
- Formula: TBD: weapon/armor stats and Special Ability data/formula interactions
- Model: Planned: data-invariant and stat/formula model for weapon, armor and Special Ability interactions.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-world-data / l2-items-core / l2-stat-core; row owner: lead
- Public citations: none - No citation yet; the owning discovery round adds public C4/Lisvus/Mobius/pre-cutover JS citations before rule registration.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: Discovery target: l2-world-data, l2-items-core and l2-stat-core weapon/armor/SA paths.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Items/C4WeaponSA.js, src/GameServer/Items/C4ArmorSets.js, src/GameServer/Items/C4WeaponSAExchange.js, src/GameServer/Items/WeaponSAService.js
- Data audit: Planned: audit C4 weapon/armor/SA tables against public references.
- Gap status: `planned`
- Issue: none
- Cross domains: D8
- Plan: Audit C4 weapon/armor stats and Special Ability data against public C4 item data; add data-invariant and formula vectors; cross-link D2 item data invariants and D8 tables.

##### `D3.enchant-upgrade` - Enchant and upgrade rules

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Enchant and upgrade rules
- In scope: yes
- Formula: TBD: enchant success/failure, safe/max enchant, grade and over-enchant consequences
- Model: Planned: enchant state and outcome invariant model.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server enchant paths and l2-items-core; row owner: lead
- Public citations: none - No citation yet; the owning discovery round adds public C4/Lisvus/Mobius/pre-cutover JS citations before rule registration.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: Discovery target: l2-server enchant paths and l2-items-core.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Enchant.js, src/GameServer/EnchantLimits.js, src/GameServer/Items/C4EnchantRules.js, src/GameServer/Items/C4EnchantScrolls.js
- Data audit: Planned: audit enchant scroll/item data and success-rate rules.
- Gap status: `planned` - Pre-cutover [Enchant] config options (weaponChance/mageWeaponChance/armorChance/accessoryChance, blessed/crystal chances, maxWeapon/maxArmor/maxAccessory, safeMax/safeMaxFull) are silently ignored by the native runtime: config.rs never parses the section and on_enchant_item uses EnchantConfig::default (D2-13, issue 321). Enchant rule registration/vectors and the pure enchant rules remain open in this D3 area.
- Issue: [#321](https://github.com/TON14/L2Solo/issues/321)
- Plan: Model enchant success/failure, safe/max enchant and over-enchant consequences (item destruction, blessed scrolls) from C4 rules and pre-cutover JS; register rule ids and data-audit vectors; parse [Enchant] config into EnchantConfig and pass it at runtime entry (D2-13, issue 321); note any hot-server gaps.

##### `D3.pvp-damage` - PvP damage rules

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: PvP damage
- In scope: yes
- Formula: PvP damage multiplier = attacker pvpPhysDmg (melee/bow), pvpPhysSkillsDmg (physical skills/blows) or pvpMagicalDmg (magic skills/drains) when attacker and target are both playable; no blanket PvP damage halving. Residual PvP defence/flags/relations to be mapped.
- Model: pvp.damage_multiplier is registered as a tested-only rule with 20 oracle vectors (19 formula/id cases + source audit), cross-checked against real C4WeaponSA.pvpMultiplier; PvP defence/flags/relations and CP absorption remain planned.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-hot-combat-core / l2-server PvP paths; row owner: lead
- Public citations: none - PvP multiplier citations are recorded on pvp.damage_multiplier; residual PvP defence/flags/relations citations are pending.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: Registered pvp.damage_multiplier: l2-hot-combat-core::damage_modifiers::pvp_multiplier + l2-server game_server::damage_modifiers and hot melee/skill/blow/bot call sites; residual PvP defence/flags/relations paths unmapped.
- JS reference: Registered reference: src/GameServer/Items/C4WeaponSA.js pvpMultiplier, src/GameServer/Actor/Attack.js prepareMeleeHit/prepareSkillDamage, src/GameServer/Actor/Generics/ReceivedHit.js; residual PvP flag/relation sources (PvpAggression.js, ArenaCombatRules.js) unmapped.
- Data audit: Registered: damage-modifiers.json carries 19 PvP formula/id vectors plus a source audit (48 weapon SAs with pvp* 1.05, 68 equipment item skill occurrences each, 1 skill-rule pvpMagicalDmg); residual PvP defence configuration and relation/flag rules have no audit yet.
- Gap status: `partial` - pvp.damage_multiplier is registered (20 vectors incl. source audit); PvP defence/halving policy, flags/karma/relations, CP absorption (D5) and kill tallies (D1) remain open.
- Issue: none
- Cross domains: D5
- Plan: Registered pvp.damage_multiplier (playable-vs-playable pvpPhysDmg/pvpPhysSkillsDmg/pvpMagicalDmg channels; 20 vectors in damage-modifiers.json cross-checked against C4WeaponSA.pvpMultiplier and the 48-weapon/68-occurrence source audit). Remaining open: PvP defence/halving-policy analysis (Lisvus vs Mobius differences), PvP flag/karma/relation legality and CP absorption (D5), and kill tallies (D1); no blanket C4 PvP damage halving is claimed.

##### `npc.strong_type_max_hp` - Strong Type maxHpMul scales NPC combat max HP

- Rule mapping: registry rule `npc.strong_type_max_hp`
- Area: Strong Type NPC combat max HP
- In scope: yes
- Formula: effectiveMaxHp = max(1, round_half_up(baseMaxHp * maxHpMul + maxHpAdd)); maxHpAdd = 0 for C4 NPC permanent skill bindings; e.g. 794 1593*2 = 3186, 798 1870*2 = 3740, 5165-5167 3054*9 = 27486, 784 1279*1/2 = 639.5 -> 640, 783 1220*1/2 = 610, 919 541*1/2 = 270.5 -> 271
- Model: C4Spec.Npc.effectAdjustedMaxHp/strongTypeMaxHp exact-rational round-half-up and max(1) model; runtime f64/f32 representation and JSON skill lookup tested-only.
- C4 authority: C4 client/public C4 > public C4 reference emulators > pre-cutover L2Solo JS reference; Strong Type maxHpMul data from data/Npcs/Skills and data/Pets/c4-quest-npcs with C4 skill semantics
- Semantic owner: l2-server NpcTemplate/spawn + living_world cold spots (C4Spec model); row owner: m4-npc
- Public citations: `l2solo-js-cold-combat-profile`, `l2solo-js-effect-stats`, `l2solo-js-half-npc-data`, `l2solo-js-legacy-npc-data`, `l2solo-js-npc`, `l2solo-js-npc-data`, `l2solo-js-npc-skills`, `l2solo-js-npc-skills-data`, `l2solo-js-quest-npcs-data`, `l2solo-js-skill-knowledgebase`, `l2solo-js-strong-type-half-skills-data`, `l2solo-js-strong-type-legacy-skills-data`, `l2solo-js-world-data-native`, `lisvus-npcskills-sql`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Npc.lean`; status `proven`; theorems `C4Spec.Proofs.Npc.effectAdjustedMaxHp_eq`, `C4Spec.Proofs.Npc.strongTypeMaxHp_eq`, `C4Spec.Proofs.Npc.effectAdjustedMaxHp_ge_one`, `C4Spec.Proofs.Npc.strongTypeMaxHp_ge_one`, `C4Spec.Proofs.Npc.strongTypeMaxHp_natCast`, `C4Spec.Proofs.Npc.strongTypeMaxHp_one_mul`, `C4Spec.Proofs.Npc.strongTypeMaxHp_half_eq`, `C4Spec.Proofs.Npc.roundHalfUp_half_nat`, `C4Spec.Proofs.Npc.roundHalfUpClamped_half_nat`, `C4Spec.Proofs.Npc.strongTypeMaxHp_half`, `C4Spec.Proofs.Npc.strongTypeMaxHpHalf_tie_rounds_up`, `C4Spec.Proofs.Npc.strongTypeMaxHp_mono_base`, `C4Spec.Proofs.Npc.strongTypeMaxHp_mono_mul`, `C4Spec.Proofs.Npc.strongTypeMaxHp_min_clamp`, `C4Spec.Proofs.Npc.strongTypeMaxHp_known_values`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/npc-strong-type-hp.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/rng.rs::js_round`; runtime: `crates/l2-server/src/data_loader.rs::NpcTemplate::effective_max_hp`, `crates/l2-server/src/data_loader.rs::apply_npc_strong_type_max_hp_muls`, `crates/l2-server/src/game_server/npc_world.rs::spawn_instance_from_blueprint`, `crates/l2-server/src/game_server/living_world.rs::build_spots`, `crates/l2-server/src/game_server/combat.rs::apply_damage_to_npc`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Npc/Npc.js`, `src/GameServer/Npc/NpcSkills.js`, `src/GameServer/Effects/EffectStats.js`, `src/GameServer/Bot/Population/ColdCombatProfile.js`, `src/GameServer/WorldDataNative.js`, `data/Npcs/Skills/c4_mobius_monsters.json`, `data/Npcs/Skills/c4_fields_of_silence_and_whispers.json`, `data/Npcs/Skills/c4_legacy_monsters.json`, `data/Pets/c4-quest-npcs.json`, `data/KnowledgeBase/skills.json`; symbols `fetchMaxHp`, `effectAdjusted`, `multiplier`, `add`, `maxHpMultiplierFor`, `templateMaxHpMultiplierFor`, `adjustedNpcStat`, `ensureNpcCold`
- Data audit: Full audit in oracle-vectors/npc-strong-type-hp.json: 588 Strong Type NPCs (584 catalog templates + 4 quest NPCs 919/920/921/5189), 7 maxHpMul skills (4303=2, 4304=3, 4305=4, 4306=5, 4307=6, 4310=9, 4311=0.5), multiplier distribution 2x 222, 4x 149, 0.5x 95, 5x 54, 3x 41, 6x 24, 9x 3, 0 passive maxHpAdd bindings (audit scans raw NPC bindings plus the raw skill-rule table; skill 211 is the only maxHpAdd skill and is unbound); examples 794 1593->3186, 798 1870->3740, 5165-5167 3054->27486, 784 1279->639.5->640, 783 1220->610, 919 541->270.5->271, 5189 2245->1122.5->1123 and Gremlin 5198 1.0x control 62.
- Gap status: `closed` - Hot spawn/respawn HP, the live max-HP snapshot read by StatusUpdate/vitals consumers (NpcInfo carries no HP slot) and overhit target_max_hp now use max(1, round_half_up(base * maxHpMul + 0)); cold bot spots scale max HP, the reward EXP coefficient (tmpl.exp, a level^2 coefficient; the pre-existing cold-bot level^2 approximation remains issue 302) and SP. Reward scaling was fixed in PR #434; the Strong Type max HP fix issue 316 is closed. C4Spec proves the exact rational rounding/clamp model; f64/f32 and skill lookup stay tested-only. Native production cold bots do not consume NpcColdRecord/progression_for_fight; see knownDivergences.
- Issue: none
- Cross domains: D1, D4, D7

##### `D3.bitfields-requirements` - Bitfields, requirements and bv_decide candidates

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Bitfields, requirements and bv_decide candidates
- In scope: yes
- Formula: TBD: bitfield/flag predicates and skill/equipment requirement checks
- Model: Planned: boolean/bitvector models suitable for Lean bv_decide; candidate list to be documented.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-stat-core / l2-skills-core; row owner: lead
- Public citations: none - No citation yet; the owning discovery round adds public C4/Lisvus/Mobius/pre-cutover JS citations before rule registration.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: Discovery target: flag/requirement checks in l2-stat-core, l2-skills-core and l2-server.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Skills/SkillRequirements.js, src/GameServer/Skills/SkillItemRequirements.js, src/GameServer/Skills/WeaponMask.js, src/GameServer/Actor/Generics/CalculateStats.js
- Data audit: Planned: audit bitfield/flag definitions from C4 data.
- Gap status: `planned`
- Issue: none
- Cross domains: D8
- Plan: Identify bitfield/flag predicates and skill/equipment requirement checks suitable for Lean bv_decide or boolean models; document candidate set and invariants; register rule ids where C4 semantics are defined.

##### `damage.target_modifiers` - Target weapon/element vulnerability, undead and race damage modifiers in hot hits

- Rule mapping: registry rule `damage.target_modifiers`
- Area: Physical, magic, blow and overhit damage
- In scope: yes
- Formula: modifier = magic ? (trait in {fire,water,wind,earth,holy,dark} ? target.<trait>Vuln : 1) : (weaponVulnStat(attackerWeaponKind, trait, skill) ? target.<stat> : 1) * (target.undead ? attacker.pAtkUndeadMul : 1) * (raceStat(target.race) ? attacker.<raceStat> : 1); damage = round(baseFormula * modifier); round occurs after the modifier for magic, blow, physical skill, charge-spender and melee
- Model: No Lean model for the f64 target-modifier product; oracle vectors pin the JS matrix and data-derived NPC terms; runtime f64/RNG wiring is tested-only.
- C4 authority: C4/L2J Lisvus calcPhysDam/calcBlowDamage/calcMagicDam/calcElementalVulnerability and getVulnerability > pre-cutover L2Solo JS HitRules.targetModifier, Attack.hitModifier, NpcTraits.isUndead and NpcSkills.passiveSkillsFor as parity reference
- Semantic owner: l2-hot-combat-core target_modifier + l2-server game_server::damage_modifiers and melee/skill/blow/bot call sites; row owner: m4-target
- Public citations: `l2solo-js-alligator-island-data`, `l2solo-js-ancient-battleground-data`, `l2solo-js-antharas-lair-data`, `l2solo-js-attack`, `l2solo-js-cold-combat-profile`, `l2solo-js-hit-rules`, `l2solo-js-npc-data`, `l2solo-js-npc-skills`, `l2solo-js-npc-skills-data`, `l2solo-js-npc-traits`, `l2solo-js-npcs-data`, `l2solo-js-quest-npcs-data`, `l2solo-js-raid-bosses-data`, `l2solo-js-skill-knowledgebase`, `lisvus-formulas-combat`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/damage-modifiers.json`
- Rust implementation: pureCore: `crates/l2-hot-combat-core/src/damage_modifiers.rs::target_modifier`, `crates/l2-hot-combat-core/src/damage_modifiers.rs::target_modifier_from_parts`, `crates/l2-hot-combat-core/src/damage_modifiers.rs::element_vuln_stat`, `crates/l2-hot-combat-core/src/damage_modifiers.rs::weapon_vuln_stat`, `crates/l2-hot-combat-core/src/damage_modifiers.rs::race_stat`, `crates/l2-hot-combat-core/src/damage_modifiers.rs::is_undead_trait`; runtime: `crates/l2-server/src/game_server/damage_modifiers.rs::target_hit_terms`, `crates/l2-server/src/game_server/damage_modifiers.rs::combined_damage_modifier`, `crates/l2-server/src/game_server/damage_modifiers.rs::npc_damage_modifiers`, `crates/l2-server/src/game_server/combat.rs::start_player_melee_swing`, `crates/l2-server/src/game_server/combat.rs::tick_single_npc_combat`, `crates/l2-server/src/game_server/bot_visibility.rs::tick_single_bot_retaliation`, `crates/l2-server/src/game_server/skills.rs::compute_skill_damage`, `crates/l2-server/src/game_server/blow_skills.rs::apply_blow_damage`, `crates/l2-server/src/game_server/blow_skills.rs::apply_charge_spender_damage`, `crates/l2-server/src/data_loader.rs::apply_npc_passive_damage_modifiers`, `crates/l2-server/src/data_loader.rs::parse_npc_template`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Combat/HitRules.js`, `src/GameServer/Actor/Attack.js`, `src/GameServer/Npc/NpcTraits.js`, `src/GameServer/Npc/NpcSkills.js`, `src/GameServer/Bot/Population/ColdCombatProfile.js`; symbols `targetModifier`, `elementVulnStat`, `weaponVulnStat`, `raceStat`, `hitModifier`, `attackKind`, `isUndead`, `passiveSkillsFor`, `npcPassiveTraitStats`
- Data audit: damage-modifiers.json: HitRules.targetModifier matrix (6 magic elements + 3 non-elements, 13 weapon-kind/trait cases, 7 mapped races + 5 unmapped races + case/undead/composition = 42 matrix cases) plus 11 real-NPC target examples (53 target formula vectors; e.g. 135 bowWpnVuln 0.5 with pAtk-monsters 1.5 -> 0.75 and 794 pAtk-insects 1.5 on a physical hit -> 1.5) and 2 loaded-NPC audit vectors, cross-checked against real HitRules.targetModifier; loaded-NPC data audits: 3808 templates (3750 base data templates after the Grand Boss overlay + 32 synthetic gatekeeper + 26 Seven Signs static templates), 2362 with traits.race, 796 mapping to a race bonus stat (animal 151, beast 194, construct 196, dragon 29, giant 24, insect 164, plant 38), 365 undead under NpcTraits.isUndead (348 flag + 17 race-only such as 409 Soul Scavenger and 10044 Barion), 960 templates with bound passive target modifiers from 25 passive skill bindings across 18 distinct skills (e.g. 956 bluntWpnVuln 1.1 + holyVuln 1.2; 1086 bowWpnVuln 1.1 + windVuln 1.15; 135 bowWpnVuln 0.5; 921 quest bowWpnVuln 0.5; 5198 control; grand-boss overlay/skillRows: 12001 Queen Ant bowWpnVuln 0.2 + fireVuln 1.5, 12169 Orfen bowWpnVuln 0.2 + fireVuln 2.0, 12054 Death Knight and 12055 Death Wraith holyVuln 1.2). Loader tests pin the same counts/examples; runtime tests pin undead 1.3x, race 1.5x, bow 0.5x, dagger 0.7x, fire 1.2x, grand-boss fire 1.5x/2.0x and holy 1.2x in real hot paths.
- Gap status: `partial` - Hot player melee, player physical/magic skills and drains, blow, charge-spender, bot melee/magic and NPC melee apply HitRules.targetModifier terms; NpcTemplate race/undead and bound passive vulnerabilities (including Grand Boss overlay templates and grand-boss c4_grand_bosses.json#skillRows; 960 loaded templates) are wired from data traits/skills; matrix/data vectors and runtime tests cover the consumer paths. Cold/expected-damage parity and a dedicated NPC-melee runtime test remain residual; cross-link https://github.com/TON14/L2Solo/issues/293 and issue 316 (NPC data).
- Issue: [#330](https://github.com/TON14/L2Solo/issues/330)

##### `pvp.damage_multiplier` - Playable-vs-playable PvP damage multipliers by channel

- Rule mapping: registry rule `pvp.damage_multiplier`
- Area: PvP damage
- In scope: yes
- Formula: multiplier = (attackerPlayable && targetPlayable) ? attacker.<pvpPhysDmg | pvpPhysSkillsDmg | pvpMagicalDmg> : 1; damage = round(baseFormula * targetModifier * multiplier)
- Model: No Lean model for the f64 PvP multiplier or playable gating; oracle vectors pin the channel/playable matrix and the id threshold; runtime wiring is tested-only.
- C4 authority: C4/L2J Lisvus PVP_*_DMG stats for L2PlayableInstance pairs > pre-cutover L2Solo JS C4WeaponSA.pvpMultiplier (ids >= 2,000,000) and Attack.prepareSkillDamage as parity reference
- Semantic owner: l2-hot-combat-core pvp_multiplier + l2-server game_server::damage_modifiers and melee/skill/blow/bot call sites; row owner: m4-target
- Public citations: `l2solo-js-attack`, `l2solo-js-c4-weapon-sa`, `l2solo-js-equipment-skills-data`, `l2solo-js-weapon-sa-data`, `lisvus-formulas-combat`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/damage-modifiers.json`
- Rust implementation: pureCore: `crates/l2-hot-combat-core/src/damage_modifiers.rs::pvp_multiplier`, `crates/l2-hot-combat-core/src/damage_modifiers.rs::is_playable_entity_id`, `crates/l2-hot-combat-core/src/damage_modifiers.rs::DamageModifierStats::pvp_damage_mul`; runtime: `crates/l2-server/src/game_server/damage_modifiers.rs::target_pvp_multiplier`, `crates/l2-server/src/game_server/damage_modifiers.rs::combined_damage_modifier`, `crates/l2-server/src/game_server/damage_modifiers.rs::skill_cast_modifier`, `crates/l2-server/src/game_server/combat.rs::start_player_melee_swing`, `crates/l2-server/src/game_server/combat.rs::tick_single_npc_combat`, `crates/l2-server/src/game_server/bot_visibility.rs::tick_single_bot_retaliation`, `crates/l2-server/src/game_server/skills.rs::compute_skill_damage`, `crates/l2-server/src/game_server/blow_skills.rs::apply_blow_damage`, `crates/l2-server/src/game_server/blow_skills.rs::apply_charge_spender_damage`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Items/C4WeaponSA.js`, `src/GameServer/Actor/Attack.js`; symbols `pvpMultiplier`, `prepareMeleeHit`, `prepareSkillDamage`
- Data audit: damage-modifiers.json: 19 PvP formula/id vectors (playable-channel matrix for melee/skill/magic x attacker/target playable combinations, id-threshold cases at 1,999,999/2,000,000/2,100,000, identity control with no blanket halving, stacked Focus SA and missing-stat default) plus one PvP source audit vector (20 PvP vectors total), cross-checked against real C4WeaponSA.pvpMultiplier with stubbed EffectStats; data audit: 48 weapon SAs carry all three PvP stats 1.05 (ids listed; 6602/6607/4831 examples), equipment item skill data has 68 occurrences of each PvP stat and skill rules carry 1 pvpMagicalDmg. Runtime tests pin player melee+magic vs bot 1.05x and bot melee+magic vs player 1.05x; player-vs-NPC runtime stays 1.0 and NPC-attacker gating is covered by pure helper vectors and code inspection.
- Gap status: `partial` - Playable-vs-playable PvP multipliers are wired on player melee, player physical/magic skills and drains, blow, charge-spender and bot melee/magic; NPC attackers and NPC targets never receive the multiplier and no blanket reduction exists. Summon/pet playable classification, PvP defence/flags/karma/relations and CP absorption (D5) and kill tallies (D1) are out of this slice; cross-link https://github.com/TON14/L2Solo/issues/293.
- Issue: [#330](https://github.com/TON14/L2Solo/issues/330)


### D4 - World / actor rules

Goal scope: Movement/geodata/pathfinding rules; zones; aggro/hatred/targeting; spawn/respawn; death/restart; NPC AI rule boundaries; relation to existing geodata/planner prototypes (planner/wish are implementation models, not C4-reference).

#### Area inventory

| Area | Rows |
| --- | --- |
| Movement, geodata and pathfinding rules | `D4.movement-geodata-pathfinding`, `movement.validate_position`, `movement.fall_damage`, `movement.underground_snap` |
| Zones and region boundaries | `D4.zones-boundaries` |
| Aggro, hatred and targeting | `D4.aggro-hatred-targeting` |
| Spawn and respawn | `D4.spawn-respawn` |
| Death and restart destinations | `D4.death-restart-destinations`, `restart.town_destination`, `restart.chaotic_point`, `restart.revive_state` |
| NPC AI rule boundaries | `D4.npc-ai-boundaries` |
| Geodata/planner/wish prototype boundary | `D4.prototype-boundary` |
| Out-of-scope: bot AI, planner, wish and knowledge systems | `D4.oos-bot-ai` |

#### Rows

| Row | Rule ID | Area | Classification | In scope | Lean | Refinement | Vectors | Gap | Owner | Issue |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `D4.movement-geodata-pathfinding` | - | Movement, geodata and pathfinding rules | open-gap | yes | not-modeled | none | - | partial | lead | [#324](https://github.com/TON14/L2Solo/issues/324) |
| `movement.validate_position` | `movement.validate_position` | Movement, geodata and pathfinding rules | tested-only | yes | proven-component | none | 1 | partial | m5-world | [#324](https://github.com/TON14/L2Solo/issues/324) |
| `movement.fall_damage` | `movement.fall_damage` | Movement, geodata and pathfinding rules | tested-only | yes | proven | none | 1 | partial | m5-world | [#324](https://github.com/TON14/L2Solo/issues/324) |
| `movement.underground_snap` | `movement.underground_snap` | Movement, geodata and pathfinding rules | tested-only | yes | proven-component | none | 1 | partial | m5-world | [#324](https://github.com/TON14/L2Solo/issues/324) |
| `D4.zones-boundaries` | - | Zones and region boundaries | open-gap | yes | not-modeled | none | - | planned | lead | [#296](https://github.com/TON14/L2Solo/issues/296) |
| `D4.aggro-hatred-targeting` | - | Aggro, hatred and targeting | open-gap | yes | not-modeled | none | - | planned | lead | [#296](https://github.com/TON14/L2Solo/issues/296) |
| `D4.spawn-respawn` | - | Spawn and respawn | open-gap | yes | not-modeled | none | - | planned | lead | - |
| `D4.death-restart-destinations` | - | Death and restart destinations | open-gap | yes | not-modeled | none | - | partial | lead | [#323](https://github.com/TON14/L2Solo/issues/323) |
| `restart.town_destination` | `restart.town_destination` | Death and restart destinations | tested-only | yes | proven-component | none | 1 | partial | m5-world | [#323](https://github.com/TON14/L2Solo/issues/323) |
| `restart.chaotic_point` | `restart.chaotic_point` | Death and restart destinations | tested-only | yes | proven-component | none | 1 | closed | m5-world | [#323](https://github.com/TON14/L2Solo/issues/323) |
| `restart.revive_state` | `restart.revive_state` | Death and restart destinations | tested-only | yes | not-modeled | none | 1 | partial | m5-world | [#323](https://github.com/TON14/L2Solo/issues/323) |
| `D4.npc-ai-boundaries` | - | NPC AI rule boundaries | open-gap | yes | not-modeled | none | - | planned | lead | - |
| `D4.prototype-boundary` | - | Geodata/planner/wish prototype boundary | open-gap | yes | not-modeled | none | - | planned | lead | - |
| `D4.oos-bot-ai` | - | Out-of-scope: bot AI, planner, wish and knowledge systems | out-of-scope | no | not-applicable | not-applicable | - | not-applicable | lead | - |

#### Row details

##### `D4.movement-geodata-pathfinding` - Movement, geodata and pathfinding rules

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Movement, geodata and pathfinding rules
- In scope: yes
- Formula: Remaining: MoveToLocation destination Z normalization (actor.size + PlayerMoveDestination), heading, geodata barriers/LOS wiring and pathfinding prototype boundaries; ValidatePosition gates, fall-damage and underground-snap pure rules are registered as movement.* rules.
- Model: Registered: movement.validate_position, movement.fall_damage and movement.underground_snap pure rules (C4Spec/Movement proofs and vectors). Remaining movement/geodata rules are planned; existing geodata prototypes are implementation models and not C4 authority.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-world-data movement rules + l2-geodata-core / l2-spatial-core (implementation models; remaining C4 rule mapping pending); row owner: lead
- Public citations: `l2solo-js-validate-position`, `lisvus-validate-position`, `l2solo-js-effect-restrictions`, `l2solo-js-weight-penalty`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: Registered pure rules: crates/l2-world-data/src/movement.rs; runtime guard: crates/l2-server/src/game_server/movement.rs::on_validate_position. Remaining/planned: crates/l2-server/src/game_server/movement.rs (MoveToLocation/StopMove destination normalization and heading), l2-geodata-core/l2-server geodata barriers/LOS (issue 296) and l2-planner/l2-wish implementation models.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Network/Request/ValidatePosition.js, src/GameServer/Network/Request/MoveToLocation.js, src/GameServer/Network/Request/StopMove.js, src/GameServer/Geodata/GeodataEngine.js, src/GameServer/Geodata/GeodataEngineNative.js (native bridge), src/GameServer/Geodata/PlayerMoveDestination.js, src/GameServer/Geodata/PathfindingWorker.js, src/GameServer/Actor/Generics/MoveTo.js
- Data audit: Registered: movement-validate-fall.json (53 vectors) and map-region/geodata inputs; remaining: geodata fixtures/data audit for LOS/barriers and MoveToLocation destination cases.
- Gap status: `partial`
- Issue: [#324](https://github.com/TON14/L2Solo/issues/324)
- Cross domains: D3, D8
- Plan: ValidatePosition immobile/cooldown gates, C4 fall-damage and underground-snap pure rules are registered and pinned by movement-validate-fall.json; remaining work is hot-path geodata/water wiring for fall/snap/barriers (issue 324), MoveToLocation destination Z normalization and heading (D4-G8/G9, issue 296 for LOS/aggro), and pathfinding prototype boundaries. Keep the 512-unit mobile tolerance as a documented native deviation.

##### `movement.validate_position` - ValidatePosition admission gates: teleport pending, immobile and fall cooldown

- Rule mapping: registry rule `movement.validate_position`
- Area: Movement, geodata and pathfinding rules
- In scope: yes
- Formula: if teleportPending -> ignore; if dead||fakeDeath||!canMove||seated||privateStore||weightPenaltyLv4 -> ignore, StopMove iff hypot(dx,dy)>16 or |dz|>64; if fallingUntil>now && !flying -> ignore; else accept (native then clamps dist_sq <= 512^2)
- Model: Pure admission decision enum over explicit gates (teleport pending, dead, Fake Death, effects can-move, seated, private store, weight-penalty immobile, fall cooldown, flying) with JS hypot/tolerance; C4Spec/Movement proves the immobile tolerance boundary cases; f64/runtime state tested-only.
- C4 authority: C4/Lisvus ValidatePosition and pre-cutover L2Solo JS ValidatePosition/EffectRestrictions/C4WeightPenalty > C4 public reference emulators
- Semantic owner: l2-world-data movement gates + l2-server ValidatePosition handler; row owner: m5-world
- Public citations: `l2solo-js-effect-restrictions`, `l2solo-js-validate-position`, `l2solo-js-weight-penalty`, `lisvus-validate-position`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Movement.lean`; status `proven-component`; theorems `C4Spec.Proofs.Movement.immobileXyTolerance_eq`, `C4Spec.Proofs.Movement.immobileZTolerance_eq`, `C4Spec.Proofs.Movement.immobileStopNeeded_boundaries`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/movement-validate-fall.json`
- Rust implementation: pureCore: `crates/l2-world-data/src/movement.rs::validate_position_decision`, `crates/l2-world-data/src/movement.rs::is_immobile`, `crates/l2-world-data/src/movement.rs::immobile_stop_needed`; runtime: `crates/l2-server/src/game_server/movement.rs::on_validate_position`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Network/Request/ValidatePosition.js`, `src/GameServer/Effects/EffectRestrictions.js`, `src/GameServer/Items/C4WeightPenalty.js`; symbols `consume`, `canMove`, `stopMovement`, `effect`, `sync`
- Data audit: movement-validate-fall.json pins 16 gate vectors (teleport precedence, each immobile source, 16/17 XY, 64/65 Z, hypot 15.62/16.28, weight penalty Lv4, fall cooldown/boundary/flying) and crossCheck replays them through the real ValidatePosition.js consume function with stubbed collaborators.
- Gap status: `partial` - Immobile/cooldown admission gate and StopMove emission are wired in on_validate_position; not applying ActionFailed to dead/immobile reports matches JS. Remaining gaps: Garden/siege barriers, PlayerTransitionRecovery, teleport-pending transition (native teleports are synchronous), underground snap and fall runtime, and the intentional 512-unit mobile-report clamp (issue 324).
- Issue: [#324](https://github.com/TON14/L2Solo/issues/324)
- Cross domains: D3

##### `movement.fall_damage` - C4 fall damage on ValidatePosition: height > 333, HP floor and SystemMessage 296

- Rule mapping: registry rule `movement.fall_damage`
- Area: Movement, geodata and pathfinding rules
- In scope: yes
- Formula: height = previousZ - nextZ; fall iff height > 333 && hasGeodata; base = height*maxHp/1000; damage = floor(max(0, base + fallAdd) * fallMul); hpAfter = (damage>0 && hp>1) ? max(1, hp - min(damage, hp-1)) : hp; MSG 296 iff damage>0; fallingUntil = now + 10000
- Model: Pure fall-damage rule over explicit Z/HP/stat/geodata/cooldown inputs; C4Spec/Movement proves the exact-rational formula, HP floor and 333/334 threshold; runtime f64 and SystemMessage 296/effect stats are tested-only and not yet wired into the hot handler.
- C4 authority: C4/Lisvus fall handling (ValidatePosition / L2PcInstance.isFalling) and pre-cutover L2Solo JS ValidatePosition.isFalling with EffectStats fallAdd/fallMul > C4 public reference emulators
- Semantic owner: l2-world-data fall-damage pure rule (runtime wiring pending hot geodata); row owner: m5-world
- Public citations: `l2solo-js-effect-stats`, `l2solo-js-validate-position`, `lisvus-validate-position`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Movement.lean`; status `proven`; theorems `C4Spec.Proofs.Movement.fallHeight_eq`, `C4Spec.Proofs.Movement.fallThroughTolerance_eq`, `C4Spec.Proofs.Movement.fallingValidationDelayMs_eq`, `C4Spec.Proofs.Movement.fallApplies_iff`, `C4Spec.Proofs.Movement.fallApplies_height_le`, `C4Spec.Proofs.Movement.fallApplies_height_334`, `C4Spec.Proofs.Movement.fallApplies_no_geodata`, `C4Spec.Proofs.Movement.fallDamage_eq_of_nonneg_mul`, `C4Spec.Proofs.Movement.fallDamage_of_negative_mul`, `C4Spec.Proofs.Movement.fallDamage_zero_of_nonpositive_base`, `C4Spec.Proofs.Movement.fallDamage_known_values`, `C4Spec.Proofs.Movement.fallHpAfter_known_values`, `C4Spec.Proofs.Movement.fallHpAfter_le_current`, `C4Spec.Proofs.Movement.fallHpAfter_ge_one_of_positive`, `C4Spec.Proofs.Movement.fallHpAfter_fixed_at_one`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/movement-validate-fall.json`
- Rust implementation: pureCore: `crates/l2-world-data/src/movement.rs::evaluate_fall`, `crates/l2-world-data/src/movement.rs::FallInput`, `crates/l2-world-data/src/movement.rs::FallOutcome`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Network/Request/ValidatePosition.js`, `src/GameServer/Effects/EffectStats.js`; symbols `isFalling`, `FALL_HEIGHT`, `FALLING_VALIDATION_DELAY_MS`, `add`, `multiplier`
- Data audit: movement-validate-fall.json pins 20 fall vectors: heights 332/333/334/1000, maxHp 0/1/100/333/1000, fallAdd negative/+100, fallMul 0/0.5/1/2, 1-HP and 0-HP floors, no-geodata/dead/flying controls and the 10 s cooldown boundary; crossCheck replays every case through the real ValidatePosition.js isFalling. Unit tests in l2-world-data additionally pin the documented non-finite sanitization (NaN vs +/-Infinity for maxHp, currentHp, fallAdd and fallMul; cooldown still set).
- Gap status: `partial` - Pure rule, C4Spec proof and vectors are complete and validated against real JS isFalling. Runtime wiring into ValidatePosition is pending a hot-path geodata has_geo/getHeight reader and fallAdd/fallMul effect-stat plumbing; the 10 s cooldown field exists on ConnSession and the admission gate honours it, but production fall cannot set it yet (like JS actor.fallingUntil it is not reset by restart). Issue 324 tracks the runtime gap. Non-finite stat sanitization is documented in knownDivergences and unit-tested.
- Issue: [#324](https://github.com/TON14/L2Solo/issues/324)
- Cross domains: D3

##### `movement.underground_snap` - ValidatePosition underground snap to the geodata floor

- Rule mapping: registry rule `movement.underground_snap`
- Area: Movement, geodata and pathfinding rules
- In scope: yes
- Formula: canCheck = !flying && !stateWater && !boat && vehicleId<=0 && hasGeo(target) && !inWaterZone(target); snapZ = floorZ iff canCheck && targetZ < previousZ && floorZ-targetZ > 100 && floorZ-previousZ <= 100; blocked if !movementAdmitted(corrected) else snapped
- Model: Pure threshold decision over canCheck/previousZ/targetZ/floorZ/movementAdmitted with a NotApplicable/NoSnap/Blocked/Snapped outcome; C4Spec/Movement proves the tolerance constant and known snap cases; runtime geodata/water state is tested-only and unwired.
- C4 authority: C4/Lisvus ValidatePosition underground handling and pre-cutover L2Solo JS ValidatePosition snapUnderground/canCheckUnderground > C4 public reference emulators
- Semantic owner: l2-world-data underground-snap pure rule (runtime wiring pending hot geodata/water model); row owner: m5-world
- Public citations: `l2solo-js-validate-position`, `lisvus-validate-position`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Movement.lean`; status `proven-component`; theorems `C4Spec.Proofs.Movement.fallThroughTolerance_eq`, `C4Spec.Proofs.Movement.undergroundSnapZ_known_values`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/movement-validate-fall.json`
- Rust implementation: pureCore: `crates/l2-world-data/src/movement.rs::underground_snap`, `crates/l2-world-data/src/movement.rs::can_check_underground`, `crates/l2-world-data/src/movement.rs::UndergroundSnapOutcome`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Network/Request/ValidatePosition.js`; symbols `snapUnderground`, `canCheckUnderground`, `movementAdmitted`, `FALL_THROUGH_TOLERANCE`
- Data audit: movement-validate-fall.json pins 8 canCheck guard vectors (flying/stateWater/boat/vehicle/geodata/water-zone/negative vehicle) and 9 snap vectors (floor-target 100/101, roof 100/101, target>=previous, blocked admission, snap-then-fall damage and below-height control); crossCheck replays them through real ValidatePosition.js consume with stubbed geodata/water/barrier collaborators.
- Gap status: `partial` - Pure guard/snap rule, vectors and real-JS consume replay are complete; runtime wiring is absent because the hot server has no geodata getHeight or water-zone/boat state, so a client below the floor is not snapped today. Issue 324 tracks the remaining runtime gap.
- Issue: [#324](https://github.com/TON14/L2Solo/issues/324)
- Cross domains: D3, D6

##### `D4.zones-boundaries` - Zones and region boundaries

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Zones and region boundaries
- In scope: yes
- Formula: TBD: zone predicates (peace/town, PvP, siege, event/duel, no-restart) and containment boundaries
- Model: Planned: zone predicate and containment boundary model.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-world-data / l2-hot-world-core zone loader; row owner: lead
- Public citations: none - No citation yet; the owning discovery round adds public C4/Lisvus/Mobius/pre-cutover JS citations before rule registration.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: Discovery target: l2-world-data zone data and l2-hot-world-core/l2-server zone checks.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/World/WorldAreaCatalog.js, src/GameServer/Geodata/GardenOfEvaBarriers.js, src/GameServer/World/GiranArena.js, src/GameServer/Actor/PvpFlag.js
- Data audit: Planned: audit C4 zone data and bounds.
- Gap status: `planned`
- Issue: [#296](https://github.com/TON14/L2Solo/issues/296)
- Cross domains: D5, D6
- Plan: Model zone predicates and containment boundaries; core peace/PvP zone work landed under issue 284 and live bot-population acceptance is tracked in issue 296; register rule ids and vectors.

##### `D4.aggro-hatred-targeting` - Aggro, hatred and targeting

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Aggro, hatred and targeting
- In scope: yes
- Formula: TBD: aggro range, LOS, level/relation rules, social aggro and target selection
- Model: Planned: aggro/hatred predicate and target-selection invariant model.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-hot-world-core NPC aggro/targeting; row owner: lead
- Public citations: none - No citation yet; the owning discovery round adds public C4/Lisvus/Mobius/pre-cutover JS citations before rule registration.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: Discovery target: l2-hot-world-core and l2-server aggro/targeting paths; issue 296 geodata LOS and hot-bot/summon aggro notes.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Npc/NpcAggro.js, src/GameServer/Npc/NpcHate.js, src/GameServer/Npc/SocialAggro.js, src/GameServer/Actor/Generics/Select.js
- Data audit: Planned: audit aggro ranges and NPC data.
- Gap status: `planned`
- Issue: [#296](https://github.com/TON14/L2Solo/issues/296)
- Cross domains: D3
- Plan: Model aggro/hatred rules (range, LOS, level/relation, social aggro, target selection) from references; issue 296 tracks geodata LOS and hot-bot/summon aggro prerequisites; add invariants and vectors.

##### `D4.spawn-respawn` - Spawn and respawn rules

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Spawn and respawn
- In scope: yes
- Formula: TBD: spawn/respawn timers, respawn location and spawn density rules
- Model: Planned: rule-level spawn/respawn boundary model (scheduling implementation excluded).
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-hot-world-core spawn paths; row owner: lead
- Public citations: none - No citation yet; the owning discovery round adds public C4/Lisvus/Mobius/pre-cutover JS citations before rule registration.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: Discovery target: l2-hot-world-core and l2-server spawn/respawn paths.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/World/Generics/SpawnNpcs.js, src/GameServer/World/DayNightSpawnManager.js, src/GameServer/World/Generics/NpcDecay.js, src/GameServer/World/TownRespawn.js
- Data audit: Planned: audit spawn tables and respawn timing data.
- Gap status: `planned`
- Issue: none
- Plan: Inventory spawn/respawn timers, respawn location and spawn density rules; treat scheduling implementation as out of scope (D8 boundary) and model only rule boundaries.

##### `D4.death-restart-destinations` - Death and restart destinations

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Death and restart destinations
- In scope: yes
- Formula: Remaining: RestartPoint locations 1/2/3 (clan hall/castle/siege headquarters), Die restart flags, arena/escape destinations, recovery EXP and party/raid resume. Location 0 is covered by restart.town_destination, restart.chaotic_point and restart.revive_state.
- Model: Registered: restart.town_destination, restart.chaotic_point and restart.revive_state (C4Spec/Restart component proofs, whole-table audit, flyweight restart-destination.json). Remaining: destination/flag selection for locations 1/2/3, Die flags, arena/escape/recall and recovery EXP.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-world-data restart rules + l2-server RestartPoint path (remaining clan-hall/castle/siege/arena models pending); row owner: lead
- Public citations: `l2solo-js-town-respawn`, `l2solo-js-restart-point`, `l2solo-js-revive`, `l2solo-js-formulas`, `l2solo-js-karma`, `lisvus-request-restart-point`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: Registered: crates/l2-world-data/src/restart.rs (pure TownRespawn rules) and crates/l2-server/src/game_server/interaction.rs::on_restart_point (location 0). Remaining: ClanHall/CastleServices/Siege/Arena destination and recovery models (issue 295/323).
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Network/Request/RestartPoint.js, src/GameServer/Actor/Generics/Die.js, src/GameServer/Actor/Generics/Revive.js, src/GameServer/Actor/Generics/TeleportTo.js, src/GameServer/World/TownRespawn.js, src/GameServer/ClanHall/Runtime.js, src/GameServer/Siege/Runtime.js, src/GameServer/Siege/CastleServices.js, src/GameServer/World/GiranArena.js
- Data audit: restart-destination.json audits all 16 towns, 121 resolved cells, 3 respawn zones, the 21_25 dungeon override, Floran->Dion, ties, nearest fallbacks, 16 chaotic groups/235 points and revive HP; remaining Die flag/location 1/2/3/arena data is not modelled yet.
- Gap status: `partial`
- Issue: [#323](https://github.com/TON14/L2Solo/issues/323)
- Cross domains: D1, D5, D6
- Plan: Location 0 regional/chaotic destination and revive state (70% HP, SocialAction 9, restart_to_town) are implemented and registered. Remaining: RestartPoint locations 1/2/3 with clan-hall/castle/siege-headquarters selection and Die flags, recovery EXP, arena GiranArena.RESTART/escape-recall destinations and finishRevive party/raid semantics (issue 295/323; cross D5/D6).

##### `restart.town_destination` - C4 regional town restart destination for RestartPoint(0)

- Rule mapping: registry rule `restart.town_destination`
- Area: Death and restart destinations
- In scope: yes
- Formula: cell = '((x>>15)+20)_((y>>15)+18)'; group = dungeonOverride(cell and z < -3790) else respawnZone(x,y) else CELL_TO_GROUP[cell]; town = TOWNS[group] else nearest XY town (strict <, earlier wins ties); dest = (TOWNS[town.respawnTown || town].locX + 50, locY, locZ)
- Model: Pure table lookups with f64 nearest-town distance and polygon ray casting, mirrored from pre-cutover TownRespawn.js; C4Spec.Restart models the gatekeeper destination offset. The REGION_GROUPS/regionGroups table is the resolved 121-cell CELL_TO_GROUP map (not the raw JS REGION_GROUPS source lists). Whole-table data audit and oracle vectors in restart-destination.json.
- C4 authority: C4/Lisvus restart points (RequestRestartPoint) > pre-cutover L2Solo JS TownRespawn/restart-point data > C4 public reference emulators
- Semantic owner: l2-world-data restart tables/pure rules + l2-server RestartPoint(0) handler; row owner: m5-world
- Public citations: `l2solo-js-restart-point`, `l2solo-js-town-respawn`, `lisvus-request-restart-point`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Restart.lean`; status `proven-component`; theorems `C4Spec.Proofs.Restart.gatekeeperOffset_known`, `C4Spec.Proofs.Restart.gatekeeperDestination_spec`, `C4Spec.Proofs.Restart.gatekeeperDestination_known`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/restart-destination.json`
- Rust implementation: pureCore: `crates/l2-world-data/src/restart.rs::restart_coords`, `crates/l2-world-data/src/restart.rs::respawn_coords`, `crates/l2-world-data/src/restart.rs::region_group`, `crates/l2-world-data/src/restart.rs::closest_town`, `crates/l2-world-data/src/restart.rs::restart_lookup_coord`; runtime: `crates/l2-server/src/game_server/interaction.rs::on_restart_point`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/World/TownRespawn.js`, `src/GameServer/Network/Request/RestartPoint.js`; symbols `getRegionGroup`, `getClosestTown`, `getRespawnCoords`, `restartCoords`, `TOWNS`, `CHAOTIC_RESPAWNS`, `REGION_GROUPS`, `RESPAWN_ZONES`, `DUNGEON_REGION_OVERRIDES`, `GATEKEEPER_RESPAWN_OFFSET`
- Data audit: restart-destination.json audits all 16 towns/coordinates, the 121-cell resolved CELL_TO_GROUP map (including the reference duplicate 19_16 -> rune_town last write), 3 respawn-zone polygons and vertex-adjacent boundary points, the cell 21_25 dungeon override at -3791/-3790/0/none, the Floran->Dion override, 2 exact XY ties (Dwarven wins over Orc and Rune), 10 nearest-town fallbacks and the (50, 0) gatekeeper offset. crossCheck compares the resolved TownRespawn.regionIndex.cells map (the raw REGION_GROUPS source object is not exported), towns, respawn zones, dungeon overrides and every destination against real TownRespawn.js; the audit vector regionGroupsNote records that regionGroups is the resolved map, not the raw source lists. restart_lookup_coord rounds the native f32 snapshot before lookup; its fractional boundary (32767.4 -> cell 20_18, 32767.5 -> cell 21_18) is unit-tested in restart.rs and pinned in the Rust oracle consumer.
- Gap status: `partial` - RestartPoint(0) town destination is fixed and wired via TownRespawn.restartCoords: map cell -> dungeon override -> respawn-zone polygon -> region group -> nearest town -> Floran->Dion -> (50, 0). The hot f32 snapshot is rounded via restart_lookup_coord before the cell lookup (JS actor positions are integers; fractional-boundary caveat documented and unit-tested). Locations 1/2/3, Die flags, recovery EXP, arena and escape destinations remain issue 295/323; the 512-unit ValidatePosition clamp is unrelated to restart. f64 nearest distance and polygon ray casting remain tested-only; tables are audited against the resolved reference JS map.
- Issue: [#323](https://github.com/TON14/L2Solo/issues/323)
- Cross domains: D1, D6

##### `restart.chaotic_point` - Chaotic PK restart point selection by region group and karma

- Rule mapping: registry rule `restart.chaotic_point`
- Area: Death and restart destinations
- In scope: yes
- Formula: karma > 0 -> points = CHAOTIC_RESPAWNS[regionGroup(x,y,z)]; if points empty -> town destination; index = min(len(points)-1, floor(roll * len(points))); dest = points[index]; karma <= 0 -> town destination
- Model: Pure integer table selection driven by karma and a single f64 roll in [0,1); C4Spec.Restart proves the karma gate, non-empty-table condition and index range; whole 16-group/235-point table audit and roll/karma vectors in restart-destination.json.
- C4 authority: C4/Lisvus restartPoints isChaotic data and RequestRestartPoint > pre-cutover L2Solo JS TownRespawn/Karma > C4 public reference emulators
- Semantic owner: l2-world-data restart tables/pure rules + l2-server RestartPoint(0) chaotic branch; row owner: m5-world
- Public citations: `l2solo-js-karma`, `l2solo-js-restart-point`, `l2solo-js-town-respawn`, `lisvus-request-restart-point`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Restart.lean`; status `proven-component`; theorems `C4Spec.Proofs.Restart.closesTowns_known`, `C4Spec.Proofs.Restart.usesChaotic_karma_zero`, `C4Spec.Proofs.Restart.usesChaotic_karma_one`, `C4Spec.Proofs.Restart.usesChaotic_karma_240`, `C4Spec.Proofs.Restart.usesChaotic_karma_negative`, `C4Spec.Proofs.Restart.usesChaotic_no_points`, `C4Spec.Proofs.Restart.chaoticIndex_lt_count`, `C4Spec.Proofs.Restart.chaoticIndex_known_values`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/restart-destination.json`
- Rust implementation: pureCore: `crates/l2-world-data/src/restart.rs::restart_coords`, `crates/l2-world-data/src/restart.rs::chaotic_respawn_coords`, `crates/l2-world-data/src/restart.rs::chaotic_index`, `crates/l2-world-data/src/restart.rs::restart_needs_roll`, `crates/l2-world-data/src/restart.rs::closes_towns`; runtime: `crates/l2-server/src/game_server/interaction.rs::on_restart_point`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/World/TownRespawn.js`, `src/GameServer/Karma.js`, `src/GameServer/Network/Request/RestartPoint.js`; symbols `getChaoticRespawnCoords`, `restartCoords`, `CHAOTIC_RESPAWNS`, `closesTowns`
- Data audit: restart-destination.json audits all 16 chaotic groups and all 235 points in table order, one representative point per group at rolls 0 / 0.5 / 0.999999, karma 0/-5 (town), karma 1/240 (chaotic) and an unmapped-cell karma fallback; crossCheck compares CHAOTIC_RESPAWNS and each selection against real TownRespawn.js.
- Gap status: `closed` - Karma > 0 selects the regional chaotic point and karma <= 0 the regional town gatekeeper; the RNG draw is consumed only when the chaotic table is non-empty, matching JS getChaoticRespawnCoords/restartCoords. Group tables (16 groups, 235 points) are fully audited. Karma semantics outside restart (town closure, teleporter refusal, scrolls) remain D1/D3b cross-links, not part of this rule.
- Issue: [#323](https://github.com/TON14/L2Solo/issues/323)
- Cross domains: D1

##### `restart.revive_state` - Town restart revive state: 70% max HP, delay-0 SocialAction 9 and restart_to_town recovery

- Rule mapping: registry rule `restart.revive_state`
- Area: Death and restart destinations
- In scope: yes
- Formula: hp = max(1, round(maxHp * 0.7)); socialAction = 9 after Revive; recoveryReason = restart_to_town; no EXP restore for town recovery
- Model: Pure respawn HP helper (max(1, round(maxHp * 0.7))), SocialAction 9 id constant and town recovery reason; wire order pinned by Rust unit/live tests and oracle HP vectors; no Lean model. Runtime uses the stacked M2-3 l2_cold_world_core::resurrect::respawn_hp helper; the D4 l2_world_data restart helper is oracle-tested for finite-value parity (both match Formulas.respawnHp for the vector maxHp values).
- C4 authority: C4/Lisvus doRevive (70% HP) and RequestRestartPoint > pre-cutover L2Solo JS RestartPoint/Revive/Formulas > C4 public reference emulators
- Semantic owner: l2-server RestartPoint revive path + l2-world-data respawn HP helper; row owner: m5-world
- Public citations: `l2solo-js-formulas`, `l2solo-js-restart-point`, `l2solo-js-revive`, `lisvus-request-restart-point`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/restart-destination.json`
- Rust implementation: pureCore: `crates/l2-world-data/src/restart.rs::respawn_hp`, `crates/l2-cold-world-core/src/resurrect.rs::respawn_hp`, `crates/l2-world-data/src/restart.rs::REVIVE_SOCIAL_ACTION_ID`; runtime: `crates/l2-server/src/game_server/interaction.rs::on_restart_point`, `crates/l2-server/src/game_server/death.rs::clear_pending_restoration_on_restart`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Network/Request/RestartPoint.js`, `src/GameServer/Actor/Generics/Revive.js`, `src/GameServer/Formulas.js`; symbols `consume`, `revive`, `respawnHp`
- Data audit: restart-destination.json pins HP for maxHp 1/5/10/15/100/101/1000 (including .5 ties) and cross-checks Formulas.respawnHp; Rust unit and live tests pin the Revive -> SocialAction 9 -> UserInfo -> TeleportTo order and the restart_to_town pending record. The Rust oracle consumer additionally asserts finite parity between l2_world_data::restart::respawn_hp and the stacked l2_cold_world_core::resurrect::respawn_hp used at runtime.
- Gap status: `partial` - HP = max(1, round(maxHp * 0.7)), MP/CP retention, pending entitlement clear (restart_to_town, no EXP restore) and SocialAction 9 wire order are wired and tested. The post-restart UserInfo carries destination coordinates before TeleportTo while JS UserInfo carries the death position (pre-existing native ordering, recorded in knownDivergences; TeleportTo is authoritative). falling_until_ms is not reset by restart, matching JS actor.fallingUntil. Clan-hall/castle EXP recovery, finishRevive party/raid markers and arena/other destinations remain issue 295/323; f64 HP rounding is tested-only. The runtime reuses the stacked M2-3 l2_cold_world_core::resurrect::respawn_hp helper; the D4 restart::respawn_hp helper is kept as the oracle/rule helper and the oracle consumer asserts finite parity between the two.
- Issue: [#323](https://github.com/TON14/L2Solo/issues/323)
- Cross domains: D1

##### `D4.npc-ai-boundaries` - NPC AI rule boundaries

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: NPC AI rule boundaries
- In scope: yes
- Formula: TBD: cast/attack decisions, skill selection, leash/return rule boundaries
- Model: Planned: deterministic rule-predicate model; scheduling and performance excluded.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-hot-world-core NPC AI paths; row owner: lead
- Public citations: none - No citation yet; the owning discovery round adds public C4/Lisvus/Mobius/pre-cutover JS citations before rule registration.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: Discovery target: l2-hot-world-core and l2-server NPC AI paths.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Npc/NpcCombatChoice.js, src/GameServer/Npc/NpcWander.js, src/GameServer/Npc/NpcTraits.js, src/GameServer/Actor/Generics/AttackRequest.js
- Data audit: Planned: audit NPC AI decision data (skills, ranges, timers).
- Gap status: `planned`
- Issue: none
- Plan: Define C4 rule boundaries for NPC AI (cast/attack decisions, skill selection, leash/return) without modelling scheduling or performance; register only deterministic rule predicates.

##### `D4.prototype-boundary` - Geodata/planner/wish prototype boundary

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Geodata/planner/wish prototype boundary
- In scope: yes
- Formula: Not a numeric formula: classification of existing Lean prototypes as C4-derived rule models versus implementation models
- Model: Planned: boundary classification table; geodata rule-level mapping is covered by D4.movement-geodata-pathfinding.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: lead (C4 reference boundary review); row owner: lead
- Public citations: none - No citation yet; the owning discovery round adds public C4/Lisvus/Mobius/pre-cutover JS citations before rule registration.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: References: crates/l2-geodata-lean, l2-planner-lean and l2-wish-lean (implementation-model prototypes).
- JS reference: Not applicable: prototype classification over existing Lean crates; no pre-cutover JS mapping is claimed.
- Data audit: Planned: prototype-to-rule mapping table.
- Gap status: `planned`
- Issue: none
- Plan: Document which existing geodata/planner/wish Lean prototypes are C4-derived rule models versus implementation models; planner/wish are implementation models and must not be cited as C4 authority; link to D8 authority/divergence row.

##### `D4.oos-bot-ai` - Bot AI, planner, wish and knowledge systems (parked bot track)

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Out-of-scope: bot AI, planner, wish and knowledge systems
- In scope: no - Parked bot track: bot AI/planner/wish/knowledge systems are implementation/simulation behaviour, not C4 reference rules; excluded from the C4 Lean model and matrix rule coverage. Pure kernels in l2-bot-*, l2-planner-* and l2-wish-* remain tracked in their own issues.
- Formula: Not a C4 rule (out-of-scope boundary).
- Model: Not modelled: out-of-scope implementation/platform concern.
- C4 authority: No C4 authority claim - out-of-scope implementation/platform boundary.
- Semantic owner: Platform/runtime boundary (not a C4 rule); row owner: lead
- Public citations: none - Out of scope; no C4 citation applies. Justification is recorded in outOfScopeReason.
- Lean: status `not-applicable`
- Refinement: status `not-applicable`
- Oracle vectors: none - Not applicable: out-of-scope boundary, no oracle vectors.
- Rust implementation: Not applicable (out of scope).
- JS reference: Not applicable (out of scope).
- Data audit: Not applicable: out-of-scope boundary.
- Gap status: `not-applicable`
- Issue: none


### D5 - PvP / karma / PK, party / raid

Goal scope: Flags/flagging, karma, PK, duel/arena, party/raid state and invariants (cross-link with D1/D3).

#### Area inventory

| Area | Rows |
| --- | --- |
| PvP flags and flagging | `D5.pvp-flags-flagging` |
| Karma and PK state | `D5.karma-pk-state` |
| PK item drop and death consequences | `D5.pk-item-drop-death-consequences` |
| Duel and arena rules | `D5.duel-arena` |
| Party and raid state invariants | `D5.party-raid-state` |
| Command channel state | `D5.command-channel-state` |

#### Rows

| Row | Rule ID | Area | Classification | In scope | Lean | Refinement | Vectors | Gap | Owner | Issue |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `D5.pvp-flags-flagging` | - | PvP flags and flagging | open-gap | yes | not-modeled | none | - | planned | lead | [#296](https://github.com/TON14/L2Solo/issues/296) |
| `D5.karma-pk-state` | - | Karma and PK state | open-gap | yes | not-modeled | none | - | planned | lead | [#296](https://github.com/TON14/L2Solo/issues/296) |
| `D5.pk-item-drop-death-consequences` | - | PK item drop and death consequences | open-gap | yes | not-modeled | none | - | partial | lead | [#295](https://github.com/TON14/L2Solo/issues/295) |
| `D5.duel-arena` | - | Duel and arena rules | open-gap | yes | not-modeled | none | - | planned | lead | - |
| `D5.party-raid-state` | - | Party and raid state invariants | open-gap | yes | not-modeled | none | - | planned | lead | [#288](https://github.com/TON14/L2Solo/issues/288) |
| `D5.command-channel-state` | - | Command channel state | open-gap | yes | not-modeled | none | - | planned | lead | - |

#### Row details

##### `D5.pvp-flags-flagging` - PvP flags and flagging

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: PvP flags and flagging
- In scope: yes
- Formula: TBD: PvP flag state machine (attack/flag triggers, 15s expiry, viewer-dependent relation updates, peace-zone refusal)
- Model: Planned: state-machine invariants for PvP flags and relation updates.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server PvP/relation paths and l2-hot-world-core; row owner: lead
- Public citations: none - No citation yet; the owning discovery round adds public C4/Lisvus/Mobius/pre-cutover JS citations before rule registration.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: Core PvP flag/karma/RelationChanged delivered under issue 284; map l2-server PvP/relation paths and l2-hot-world-core.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Actor/PvpFlag.js, src/GameServer/Social/PvpAggression.js, src/GameServer/Social/PvpResponsibility.js, src/GameServer/World/Generics/NpcBypasses/Arena.js
- Data audit: Planned: audit flag/expiry/relation rules and fixtures.
- Gap status: `planned`
- Issue: [#296](https://github.com/TON14/L2Solo/issues/296)
- Cross domains: D3, D4
- Plan: Model PvP flag state machine and peace-zone refusal/relation rules; core delivered under issue 284 and live bot-population TCP acceptance is tracked in issue 296; add state invariants and vectors.

##### `D5.karma-pk-state` - Karma and PK state

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Karma and PK state
- In scope: yes
- Formula: TBD: karma and PK counters, thresholds, kill tally rules and relation effects
- Model: Planned: integer counters/thresholds and relation invariant model.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server karma/PK paths and l2-hot-world-core; row owner: lead
- Public citations: none - No citation yet; the owning discovery round adds public C4/Lisvus/Mobius/pre-cutover JS citations before rule registration.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: Karma/PK tally persistence delivered under issue 284; player-vs-player tally extension noted in issue 295 item 5.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Karma.js, src/GameServer/Actor/Generics/PkDeathDrop.js, src/GameServer/Actor/PvpFlag.js
- Data audit: Planned: audit karma/PK thresholds and tally rules.
- Gap status: `planned`
- Issue: [#296](https://github.com/TON14/L2Solo/issues/296)
- Cross domains: D4
- Plan: Model karma/PK counters, kill tally rules, karma thresholds and relation effects; issue 295 item 5 notes player-vs-player kill tallies can extend beyond bot targets; add invariants and vectors.

##### `D5.pk-item-drop-death-consequences` - PK item drop and death consequences

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: PK item drop and death consequences
- In scope: yes
- Formula: D1 death.karma_item_drop covers the karma branch (karma > 0 && pk >= 5, drop chance default 70%, item 50/40/10, 10-item limit, eligibility exclusions, active-siege/arena skip, C4 PvP-zone and either-direction clan-war guard criteria) and D1 death.penalty_context_derivation covers death-context derivation. Remaining: C4 non-karma NPC-killer branch (5%/70%/25%/5%, limit 3), full non-droppable/pet-lock item taxonomy (runtime hardcodes is_shadow/is_hero/is_newbie/pet_locked=false), and arena/PvP-zone/festival/GM runtime models.
- Model: Karma-branch PkDropPolicy/PkDeathDrop criteria are modelled and vector-pinned in D1; the NPC-kill branch and full item taxonomy are not yet modelled.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server death/PK item drop paths; row owner: lead
- Public citations: `l2solo-js-c4-beginner-shots`, `l2solo-js-die`, `l2solo-js-pk-death-drop`, `l2solo-js-pk-drop-policy`, `lisvus-pc-death`, `lisvus-pvp-properties`, `lisvus-rates-properties`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - D1 oracle-vectors/pk-item-drop.json covers karma drop enablement, chances, eligibility, RNG draw order and death-context exemptions; NPC-kill branch and item-taxonomy vectors remain open.
- Rust implementation: l2-cold-world-core pk_drop.rs (karma branch criteria) + l2-server death.rs (apply_pk_death_drop); C4 non-karma NPC-killer branch is absent.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/PkDropPolicy.js, src/GameServer/Actor/Generics/PkDeathDrop.js, src/GameServer/Actor/Generics/Die.js
- Data audit: D1 audited Lisvus Rates.properties KarmaRateDrop/KarmaDropLimit/PlayerRateDrop/PlayerDropLimit and PVP.properties MinimumPKRequiredToDrop=5; the full non-droppable/pet-lock item taxonomy remains a D2 cross-link (D1 R8), and runtime eligibility hardcodes is_shadow/is_hero/is_newbie/pet_locked=false.
- Gap status: `partial` - Karma-branch PK drop, exemptions and scalar policy are registered under D1 death.karma_item_drop with vectors and runtime tests; runtime item eligibility hardcodes is_shadow/is_hero/is_newbie/pet_locked=false (pre-existing limitation). Open: C4 non-karma NPC-killer drop branch (deferred, issue 295), D2 item taxonomy/non-droppable list, pet-locked detection, and arena/PvP-zone/festival/GM runtime models (issue 295).
- Issue: [#295](https://github.com/TON14/L2Solo/issues/295)
- Cross domains: D1
- Plan: Keep the D1 karma branch as the registered baseline; decide the C4 non-karma NPC-killer drop branch (5%/70%/25%/5%, limit 3) with D2 item taxonomy and real shadow/hero/newbie/pet-locked metadata; add arena/PvP-zone/festival/GM runtime models or record them as known divergences; extend non-droppable/pet-lock data audit.

##### `D5.duel-arena` - Duel and arena rules

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Duel and arena rules
- In scope: yes
- Formula: TBD: duel/arena start/end/cancel rules, no-penalty contexts and cooldown/restart behavior
- Model: Planned: rule-level duel/arena state and no-penalty context model.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server duel/arena paths; row owner: lead
- Public citations: none - No citation yet; the owning discovery round adds public C4/Lisvus/Mobius/pre-cutover JS citations before rule registration.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: Discovery target: l2-server duel/arena paths; issue 295 arena/duel no-penalty context wiring.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/World/ArenaDuelService.js, src/GameServer/World/ArenaCombatRules.js, src/GameServer/World/ArenaBuffEligibility.js, src/GameServer/World/GiranArena.js
- Data audit: Planned: audit duel/arena configuration and rules.
- Gap status: `planned`
- Issue: none
- Cross domains: D1
- Plan: Inventory C4 duel/arena start/end/cancel rules, no-penalty contexts and cooldown/restart behavior; cross-link D1 death.no_penalty_contexts and issue 295 arena/duel context wiring; register rule ids and vectors.

##### `D5.party-raid-state` - Party and raid state invariants

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Party and raid state invariants
- In scope: yes
- Formula: TBD: party/raid membership, leader, loot/EXP sharing eligibility, range/level rules
- Model: Planned: party/raid state invariants; reward formulas are modelled in exp.party_* rows.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-party-core / l2-server party state; row owner: lead
- Public citations: none - No citation yet; the owning discovery round adds public C4/Lisvus/Mobius/pre-cutover JS citations before rule registration.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: Party state delivered under issue 285; map l2-party-core and l2-server party state paths.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Actor/PartyRewardMath.js, src/GameServer/World/PartyMembershipPublication.js, src/GameServer/World/PvpPartyMembershipKeys.js, src/GameServer/World/Generics/NativePartyProtocol.js
- Data audit: Planned: audit party/raid eligibility rules and fixtures.
- Gap status: `planned`
- Issue: [#288](https://github.com/TON14/L2Solo/issues/288)
- Cross domains: D1
- Plan: Model party/raid state invariants (membership, leader, loot/EXP sharing eligibility, range/level rules) and cross-link D1 party reward formulas; party state delivered under issue 285 and parity tests tracked in issue 288; add invariants and vectors.

##### `D5.command-channel-state` - Command-channel state rules

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Command channel state
- In scope: yes
- Formula: TBD: command-channel membership, bonus and state rules
- Model: Planned: command-channel state invariant model.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-party-core / l2-server command-channel paths; row owner: lead
- Public citations: none - No citation yet; the owning discovery round adds public C4/Lisvus/Mobius/pre-cutover JS citations before rule registration.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: Discovery target: l2-server command-channel state paths.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/World/Generics/NativePartyHubProtocol.js, src/GameServer/World/Generics/NativePartyProtocol.js, src/GameServer/Actor/PartyRewardMath.js
- Data audit: Planned: audit command-channel membership/state rules.
- Gap status: `planned`
- Issue: none
- Cross domains: D1
- Plan: Model command-channel membership/bonus/state rules and differences from party; coordinate with D1 command-channel reward row; register rule ids and vectors.


### D6 - Social / events

Goal scope: Clans/alliances, clan wars, sieges/castles/clan halls, Seven Signs, Olympiad/heroes/noblesse, manor/fishing/dimensional rift (rule-level).

#### Area inventory

| Area | Rows |
| --- | --- |
| Clans and alliances | `D6.clans-alliances`, `clan.creation_requirements`, `clan.name_validation`, `clan.member_limit`, `clan.invite_conditions`, `clan.join_cooldown`, `clan.invite_acceptance`, `clan.membership_exit`, `clan.dissolve`, `clan.privileges`, `clan.title_and_crest`, `clan.level_requirements`, `clan.level_up_cost`, `alliance.identity_and_relations`, `alliance.management` |
| Clan wars | `D6.clan-wars`, `clan_war.declaration_requirements`, `clan_war.direction_and_state`, `clan_war.relation_bits`, `clan_war.quartering_input`, `clan_war.period_and_cooldown` |
| Sieges, castles and clan halls | `D6.sieges-castles-clan-halls`, `siege.registration_eligibility`, `siege.side_and_participant`, `siege.relation_bits`, `siege.zone_and_territory`, `siege.artifacts_and_capture`, `siege.headquarters_and_siege_skills`, `siege.structures_and_guards`, `siege.castle_services_and_recovery`, `siege.death_and_restart`, `clan_hall.auction_and_rent`, `clan_hall.functions` |
| Seven Signs | `D6.seven-signs`, `seven_signs.cycle_periods`, `seven_signs.standings_and_seals`, `seven_signs.faction_join`, `seven_signs.contribution_exchange`, `seven_signs.claim_and_cash`, `seven_signs.dungeon_access`, `seven_signs.festival_round`, `seven_signs.certificates`, `seven_signs.mammon_market_forge`, `seven_signs.record_item`, `seven_signs.strife_effects`, `seven_signs.priest_blessing` |
| Olympiad, heroes and noblesse | `D6.olympiad-heroes-noblesse`, `olympiad.competition`, `olympiad.hero_selection_and_status`, `noblesse.grant_and_status` |
| Manor, fishing and dimensional rift | `D6.manor-fishing-rift`, `manor.seed_catalog`, `manor.sow_chance`, `manor.harvest_chance_and_yield`, `manor.order_and_trade`, `fishing.rod_and_shot`, `fishing.extractable_catch`, `fishing.activity`, `rift.diamond_exchange`, `rift.passage_access` |
| Out-of-scope: bot clan simulation and event scripts | `D6.oos-bot-clan-simulation`, `D6.oos-event-timers-scripts` |

#### Rows

| Row | Rule ID | Area | Classification | In scope | Lean | Refinement | Vectors | Gap | Owner | Issue |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `D6.clans-alliances` | - | Clans and alliances | open-gap | yes | not-modeled | none | 3 | partial | lead | [#325](https://github.com/TON14/L2Solo/issues/325) |
| `D6.clan-wars` | - | Clan wars | open-gap | yes | not-modeled | none | 1 | open | lead | [#334](https://github.com/TON14/L2Solo/issues/334) |
| `D6.sieges-castles-clan-halls` | - | Sieges, castles and clan halls | open-gap | yes | not-modeled | none | 2 | open | lead | [#334](https://github.com/TON14/L2Solo/issues/334) |
| `D6.seven-signs` | - | Seven Signs | open-gap | yes | not-modeled | none | 1 | open | lead | [#333](https://github.com/TON14/L2Solo/issues/333) |
| `D6.olympiad-heroes-noblesse` | - | Olympiad, heroes and noblesse | open-gap | yes | not-modeled | none | 1 | open | lead | [#350](https://github.com/TON14/L2Solo/issues/350) |
| `D6.manor-fishing-rift` | - | Manor, fishing and dimensional rift | open-gap | yes | not-modeled | none | 1 | open | lead | [#348](https://github.com/TON14/L2Solo/issues/348) |
| `clan.creation_requirements` | `clan.creation_requirements` | Clans and alliances | tested-only | yes | not-modeled | none | 1 | partial | cov-d67 | [#325](https://github.com/TON14/L2Solo/issues/325) |
| `clan.name_validation` | `clan.name_validation` | Clans and alliances | modeled-invariant | yes | proven-component | none | 1 | closed | cov-d67 | - |
| `clan.member_limit` | `clan.member_limit` | Clans and alliances | modeled-invariant | yes | proven-component | none | 1 | partial | cov-d67 | [#325](https://github.com/TON14/L2Solo/issues/325) |
| `clan.invite_conditions` | `clan.invite_conditions` | Clans and alliances | tested-only | yes | not-modeled | none | 1 | partial | cov-d67 | [#325](https://github.com/TON14/L2Solo/issues/325) |
| `clan.join_cooldown` | `clan.join_cooldown` | Clans and alliances | modeled-invariant | yes | proven-component | none | 1 | partial | cov-d67 | [#325](https://github.com/TON14/L2Solo/issues/325) |
| `clan.invite_acceptance` | `clan.invite_acceptance` | Clans and alliances | tested-only | yes | not-modeled | none | 1 | partial | cov-d67 | [#325](https://github.com/TON14/L2Solo/issues/325) |
| `clan.membership_exit` | `clan.membership_exit` | Clans and alliances | tested-only | yes | not-modeled | none | 1 | partial | cov-d67 | [#325](https://github.com/TON14/L2Solo/issues/325) |
| `clan.dissolve` | `clan.dissolve` | Clans and alliances | tested-only | yes | not-modeled | none | 1 | partial | cov-d67 | [#325](https://github.com/TON14/L2Solo/issues/325) |
| `clan.privileges` | `clan.privileges` | Clans and alliances | modeled-invariant | yes | proven-component | none | 1 | partial | cov-d67 | [#334](https://github.com/TON14/L2Solo/issues/334) |
| `clan.title_and_crest` | `clan.title_and_crest` | Clans and alliances | tested-only | yes | not-modeled | none | 1 | partial | cov-d67 | [#325](https://github.com/TON14/L2Solo/issues/325) |
| `clan.level_requirements` | `clan.level_requirements` | Clans and alliances | modeled-invariant | yes | proven-component | none | 1 | partial | cov-d67 | [#326](https://github.com/TON14/L2Solo/issues/326) |
| `clan.level_up_cost` | `clan.level_up_cost` | Clans and alliances | tested-only | yes | not-modeled | none | 1 | partial | cov-d67 | [#326](https://github.com/TON14/L2Solo/issues/326) |
| `alliance.identity_and_relations` | `alliance.identity_and_relations` | Clans and alliances | tested-only | yes | not-modeled | none | 1 | partial | cov-d67 | [#334](https://github.com/TON14/L2Solo/issues/334) |
| `alliance.management` | `alliance.management` | Clans and alliances | open-gap | yes | not-modeled | none | 1 | open | cov-d67 | [#349](https://github.com/TON14/L2Solo/issues/349) |
| `clan_war.declaration_requirements` | `clan_war.declaration_requirements` | Clan wars | modeled-invariant | yes | proven-component | none | 1 | partial | cov-d67 | [#334](https://github.com/TON14/L2Solo/issues/334) |
| `clan_war.direction_and_state` | `clan_war.direction_and_state` | Clan wars | modeled-invariant | yes | proven-component | none | 1 | partial | cov-d67 | [#334](https://github.com/TON14/L2Solo/issues/334) |
| `clan_war.relation_bits` | `clan_war.relation_bits` | Clan wars | modeled-invariant | yes | proven-component | none | 1 | partial | cov-d67 | [#334](https://github.com/TON14/L2Solo/issues/334) |
| `clan_war.quartering_input` | `clan_war.quartering_input` | Clan wars | modeled-invariant | yes | proven-component | none | 1 | partial | cov-d67 | [#295](https://github.com/TON14/L2Solo/issues/295) |
| `clan_war.period_and_cooldown` | `clan_war.period_and_cooldown` | Clan wars | open-gap | yes | not-modeled | none | 1 | open | cov-d67 | [#334](https://github.com/TON14/L2Solo/issues/334) |
| `siege.registration_eligibility` | `siege.registration_eligibility` | Sieges, castles and clan halls | modeled-invariant | yes | proven-component | none | 1 | partial | cov-d67 | [#334](https://github.com/TON14/L2Solo/issues/334) |
| `siege.side_and_participant` | `siege.side_and_participant` | Sieges, castles and clan halls | modeled-invariant | yes | proven-component | none | 1 | partial | cov-d67 | [#334](https://github.com/TON14/L2Solo/issues/334) |
| `siege.relation_bits` | `siege.relation_bits` | Sieges, castles and clan halls | modeled-invariant | yes | proven-component | none | 1 | partial | cov-d67 | [#334](https://github.com/TON14/L2Solo/issues/334) |
| `siege.zone_and_territory` | `siege.zone_and_territory` | Sieges, castles and clan halls | tested-only | yes | not-modeled | none | 1 | partial | cov-d67 | [#212](https://github.com/TON14/L2Solo/issues/212) |
| `siege.artifacts_and_capture` | `siege.artifacts_and_capture` | Sieges, castles and clan halls | modeled-invariant | yes | proven-component | none | 1 | open | cov-d67 | [#334](https://github.com/TON14/L2Solo/issues/334) |
| `siege.headquarters_and_siege_skills` | `siege.headquarters_and_siege_skills` | Sieges, castles and clan halls | tested-only | yes | proven-component | none | 1 | open | cov-d67 | [#334](https://github.com/TON14/L2Solo/issues/334) |
| `siege.structures_and_guards` | `siege.structures_and_guards` | Sieges, castles and clan halls | data-verified | yes | not-modeled | none | 1 | partial | cov-d67 | [#212](https://github.com/TON14/L2Solo/issues/212) |
| `siege.castle_services_and_recovery` | `siege.castle_services_and_recovery` | Sieges, castles and clan halls | modeled-invariant | yes | proven-component | none | 1 | open | cov-d67 | [#212](https://github.com/TON14/L2Solo/issues/212) |
| `siege.death_and_restart` | `siege.death_and_restart` | Sieges, castles and clan halls | modeled-invariant | yes | proven-component | none | 1 | partial | cov-d67 | [#295](https://github.com/TON14/L2Solo/issues/295) |
| `clan_hall.auction_and_rent` | `clan_hall.auction_and_rent` | Sieges, castles and clan halls | modeled-invariant | yes | proven-component | none | 1 | open | cov-d67 | [#349](https://github.com/TON14/L2Solo/issues/349) |
| `clan_hall.functions` | `clan_hall.functions` | Sieges, castles and clan halls | tested-only | yes | not-modeled | none | 1 | open | cov-d67 | [#349](https://github.com/TON14/L2Solo/issues/349) |
| `seven_signs.cycle_periods` | `seven_signs.cycle_periods` | Seven Signs | modeled-invariant | yes | proven-component | none | 1 | partial | cov-d67 | [#333](https://github.com/TON14/L2Solo/issues/333) |
| `seven_signs.standings_and_seals` | `seven_signs.standings_and_seals` | Seven Signs | modeled-invariant | yes | proven-component | none | 1 | partial | cov-d67 | [#333](https://github.com/TON14/L2Solo/issues/333) |
| `seven_signs.faction_join` | `seven_signs.faction_join` | Seven Signs | modeled-invariant | yes | proven-component | none | 1 | partial | cov-d67 | [#333](https://github.com/TON14/L2Solo/issues/333) |
| `seven_signs.contribution_exchange` | `seven_signs.contribution_exchange` | Seven Signs | modeled-invariant | yes | proven-component | none | 1 | open | cov-d67 | [#333](https://github.com/TON14/L2Solo/issues/333) |
| `seven_signs.claim_and_cash` | `seven_signs.claim_and_cash` | Seven Signs | modeled-invariant | yes | proven-component | none | 1 | open | cov-d67 | [#333](https://github.com/TON14/L2Solo/issues/333) |
| `seven_signs.dungeon_access` | `seven_signs.dungeon_access` | Seven Signs | modeled-invariant | yes | proven-component | none | 1 | open | cov-d67 | [#333](https://github.com/TON14/L2Solo/issues/333) |
| `seven_signs.festival_round` | `seven_signs.festival_round` | Seven Signs | tested-only | yes | proven-component | none | 1 | open | cov-d67 | [#333](https://github.com/TON14/L2Solo/issues/333) |
| `seven_signs.certificates` | `seven_signs.certificates` | Seven Signs | modeled-invariant | yes | proven-component | none | 1 | open | cov-d67 | [#333](https://github.com/TON14/L2Solo/issues/333) |
| `seven_signs.mammon_market_forge` | `seven_signs.mammon_market_forge` | Seven Signs | data-verified | yes | not-modeled | none | 1 | open | cov-d67 | [#333](https://github.com/TON14/L2Solo/issues/333) |
| `seven_signs.record_item` | `seven_signs.record_item` | Seven Signs | tested-only | yes | not-modeled | none | 1 | partial | cov-d67 | [#333](https://github.com/TON14/L2Solo/issues/333) |
| `seven_signs.strife_effects` | `seven_signs.strife_effects` | Seven Signs | modeled-invariant | yes | proven-component | none | 1 | open | cov-d67 | [#333](https://github.com/TON14/L2Solo/issues/333) |
| `seven_signs.priest_blessing` | `seven_signs.priest_blessing` | Seven Signs | tested-only | yes | not-modeled | none | 1 | open | cov-d67 | [#333](https://github.com/TON14/L2Solo/issues/333) |
| `olympiad.competition` | `olympiad.competition` | Olympiad, heroes and noblesse | open-gap | yes | not-modeled | none | 1 | open | cov-d67 | [#350](https://github.com/TON14/L2Solo/issues/350) |
| `olympiad.hero_selection_and_status` | `olympiad.hero_selection_and_status` | Olympiad, heroes and noblesse | open-gap | yes | not-modeled | none | 1 | open | cov-d67 | [#350](https://github.com/TON14/L2Solo/issues/350) |
| `noblesse.grant_and_status` | `noblesse.grant_and_status` | Olympiad, heroes and noblesse | open-gap | yes | not-modeled | none | 1 | open | cov-d67 | [#350](https://github.com/TON14/L2Solo/issues/350) |
| `manor.seed_catalog` | `manor.seed_catalog` | Manor, fishing and dimensional rift | data-verified | yes | not-modeled | none | 1 | partial | cov-d67 | [#348](https://github.com/TON14/L2Solo/issues/348) |
| `manor.sow_chance` | `manor.sow_chance` | Manor, fishing and dimensional rift | modeled-invariant | yes | proven-component | none | 1 | partial | cov-d67 | [#348](https://github.com/TON14/L2Solo/issues/348) |
| `manor.harvest_chance_and_yield` | `manor.harvest_chance_and_yield` | Manor, fishing and dimensional rift | modeled-invariant | yes | proven-component | none | 1 | partial | cov-d67 | [#348](https://github.com/TON14/L2Solo/issues/348) |
| `manor.order_and_trade` | `manor.order_and_trade` | Manor, fishing and dimensional rift | tested-only | yes | not-modeled | none | 1 | open | cov-d67 | [#348](https://github.com/TON14/L2Solo/issues/348) |
| `fishing.rod_and_shot` | `fishing.rod_and_shot` | Manor, fishing and dimensional rift | modeled-invariant | yes | proven-component | none | 1 | open | cov-d67 | [#348](https://github.com/TON14/L2Solo/issues/348) |
| `fishing.extractable_catch` | `fishing.extractable_catch` | Manor, fishing and dimensional rift | data-verified | yes | not-modeled | none | 1 | partial | cov-d67 | [#220](https://github.com/TON14/L2Solo/issues/220) |
| `fishing.activity` | `fishing.activity` | Manor, fishing and dimensional rift | open-gap | yes | not-modeled | none | 1 | open | cov-d67 | [#348](https://github.com/TON14/L2Solo/issues/348) |
| `rift.diamond_exchange` | `rift.diamond_exchange` | Manor, fishing and dimensional rift | modeled-invariant | yes | proven-component | none | 1 | open | cov-d67 | [#348](https://github.com/TON14/L2Solo/issues/348) |
| `rift.passage_access` | `rift.passage_access` | Manor, fishing and dimensional rift | open-gap | yes | not-modeled | none | 1 | open | cov-d67 | [#327](https://github.com/TON14/L2Solo/issues/327) |
| `D6.oos-bot-clan-simulation` | - | Out-of-scope: bot clan simulation and event scripts | out-of-scope | no | not-applicable | not-applicable | - | not-applicable | cov-d67 | - |
| `D6.oos-event-timers-scripts` | - | Out-of-scope: bot clan simulation and event scripts | out-of-scope | no | not-applicable | not-applicable | - | not-applicable | cov-d67 | - |

#### Row details

##### `D6.clans-alliances` - Clans and alliances

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Clans and alliances
- In scope: yes
- Formula: Clan creation/name/member limits, invite/join/cooldown/acceptance, exit/dissolve, privileges, title/crest and alliance identity/management rules (54 D6 rules registered under this and peer rows).
- Model: C4Spec.Clan component model + vector/data audits per child rule row; see rows clan.*, alliance.*.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-clan-core / l2-server clan paths; row owner: lead
- Public citations: `l2solo-js-clan-rules`, `l2solo-js-clan-service`, `l2solo-js-clan-invite`, `l2solo-js-clan-wars-doc`, `l2solo-rust-c4-rules-core`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/clan-lifecycle.json`, `oracle-vectors/clan-level.json`, `oracle-vectors/clan-war.json`
- Rust implementation: Discovery target: crates/l2-clan-core and l2-server clan paths; issue 297 clan maintenance/parity residuals.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Clan/ClanRules.js, src/GameServer/Clan/ClanMembershipPolicy.js, src/GameServer/Clan/ClanAllianceRules.js, src/GameServer/Clan/ClanAllianceService.js
- Data audit: See child rows; clan/alliance data audits and vectors listed on each rule row.
- Gap status: `partial`
- Issue: [#325](https://github.com/TON14/L2Solo/issues/325)
- Cross domains: D5
- Plan: Hot join/leave lifecycle/capacity/cooldown gaps tracked in issue 325; clan level-up in issue 326; general alliance management in issue 349. Child rule rows carry the formal model/vectors.

##### `D6.clan-wars` - Clan wars

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Clan wars
- In scope: yes
- Formula: Directed clan-war declaration predicate, state/relation/revision, viewer-relative relation bits, outgoing-declaration quartering input and unresolved period/cooldown.
- Model: C4Spec.Clan war predicates/bits model + vectors (oracle-vectors/clan-war.json).
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-clan-core / l2-server clan war paths; row owner: lead
- Public citations: `l2solo-js-clan-wars-doc`, `l2solo-js-clan-war-rules`, `l2solo-js-clan-war-runtime`, `l2solo-js-clan-war-config`, `l2solo-js-death-experience`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/clan-war.json`
- Rust implementation: Discovery target: l2-server clan war relation paths; issue 297 player RelationChanged clan-war bits.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Clan/ClanWarRules.js, src/GameServer/Clan/ClanWarConfig.js, src/GameServer/Clan/ClanWarRuntime.js, src/GameServer/Clan/ClanWarPolicy.js
- Data audit: Clan-war matrix/relation vectors; no data table.
- Gap status: `open`
- Issue: [#334](https://github.com/TON14/L2Solo/issues/334)
- Cross domains: D1, D5
- Plan: Player war state/relation/list commands unwired (issue 334); manual member minimum and war period authority unresolved (R-D6-2/R-D6-3). Child rows carry rule models/vectors.

##### `D6.sieges-castles-clan-halls` - Sieges, castles and clan halls

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Sieges, castles and clan halls
- In scope: yes
- Formula: Siege registration/side/relation/zones/capture/headquarters/structures/services/death-restart and clan-hall auction/functions rules.
- Model: C4Spec.Siege component model + vectors (oracle-vectors/siege-rules.json, clan-hall.json) + data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-siege-core / l2-server siege and castle paths; row owner: lead
- Public citations: `l2solo-js-siege-rules`, `l2solo-js-castle-siege`, `l2solo-js-siege-runtime`, `l2solo-js-castle-services`, `l2solo-js-clan-hall-policy`, `l2solo-data-castle-services`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/siege-rules.json`, `oracle-vectors/clan-hall.json`
- Rust implementation: Discovery target: crates/l2-siege-core and l2-server siege/castle/clan-hall paths; issue 297 relation sync and recovery; issue 295 restart flags.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Siege/Rules.js, src/GameServer/Siege/CastleSiege.js, src/GameServer/Siege/PlayerSiege.js, src/GameServer/ClanHall/Policy.js, src/GameServer/ClanHall/Runtime.js
- Data audit: Siege/clan-hall data counts and tables audited in oracle-vectors/siege-rules.json and clan-hall.json.
- Gap status: `open`
- Issue: [#334](https://github.com/TON14/L2Solo/issues/334)
- Cross domains: D1, D4
- Plan: Player siege registration/capture/ownership (issue 334); castle services data errors (issue 212) and recovery follow-ups (issue 297); clan-hall auction/functions and alliance management (issue 349).

##### `D6.seven-signs` - Seven Signs rules

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Seven Signs
- In scope: yes
- Formula: Seven Signs cycle, standings/seals, join gates, contribution/claim/cash, dungeon access, festival, certificates, Mammon/forge, record item, Strife effects and priest blessing.
- Model: C4Spec.SevenSigns component model + vectors (oracle-vectors/seven-signs.json) + data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server Seven Signs paths; row owner: lead
- Public citations: `l2solo-js-seven-signs-rules`, `l2solo-js-seven-signs`, `l2solo-js-seven-signs-festival`, `l2solo-js-seven-signs-dialog`, `l2solo-data-seven-signs`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/seven-signs.json`
- Rust implementation: Discovery target: l2-server Seven Signs paths.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Events/SevenSigns/Rules.js, src/GameServer/Events/SevenSigns/Status.js, src/GameServer/Events/SevenSigns/Festival.js, src/GameServer/Events/SevenSigns/Mammon.js
- Data audit: Seven Signs tables (37 locations, 8 festival keys, 60 monsters, 28 store, 73 merchant, 68 unseal, 3,033 upgrade, 14 travel, 20 mercenaries) audited in oracle-vectors/seven-signs.json.
- Gap status: `open`
- Issue: [#333](https://github.com/TON14/L2Solo/issues/333)
- Cross domains: D2, D7
- Plan: Seven Signs runtime incomplete (issue 333); timezone divergence R-D6-5 recorded; child rows carry rule models/vectors.

##### `D6.olympiad-heroes-noblesse` - Olympiad, heroes and noblesse

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Olympiad, heroes and noblesse
- In scope: yes
- Formula: Olympiad competition, hero selection/status and Noblesse grant/status (authority blocked; no numeric formulas invented).
- Model: No Lean model: authority-blocked; gap-audit vectors only.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server Olympiad/noblesse paths; row owner: lead
- Public citations: `l2solo-data-npcs-tree`, `l2solo-data-items-tree`, `l2solo-js-datacache`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/olympiad-noblesse.json`
- Rust implementation: Discovery target: l2-server Olympiad/hero/noblesse paths.
- JS reference: No pre-cutover JS files for Olympiad, heroes or noblesse found under src/GameServer at commit b7df731ac2c00d773611f4e354ed4615398aa414; confirm scope in discovery.
- Data audit: Spawns 8688/8690 present; no Olympiad/hero/Noblesse state or hero items 6611-6621.
- Gap status: `open`
- Issue: [#350](https://github.com/TON14/L2Solo/issues/350)
- Cross domains: D5
- Plan: Pin C4/Lisvus/Mobius authority and decide scope; open-gap tracked by issue 350.

##### `D6.manor-fishing-rift` - Manor, fishing and dimensional rift

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Manor, fishing and dimensional rift
- In scope: yes
- Formula: Manor seed/sow/harvest/order-trade, fishing rod/extractable/activity and dimensional diamond exchange/rift access rules.
- Model: C4Spec.Manor component model + vectors (oracle-vectors/manor-fishing-rift.json) + data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server manor/fishing/rift paths; row owner: lead
- Public citations: `l2solo-js-manor-data`, `l2solo-js-castle-manor`, `l2solo-js-diamond-catalog`, `l2solo-js-diamond-exchange`, `l2solo-js-c4-extractable`, `l2solo-data-castle-services`, `l2solo-data-dimensional-diamonds`, `l2solo-data-extractable-items`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/manor-fishing-rift.json`
- Rust implementation: Discovery target: l2-server manor, fishing and dimensional rift paths.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Manor/ManorData.js, src/GameServer/Siege/CastleManor.js, src/GameServer/Items/DimensionalDiamondCatalog.js; no dedicated fishing or rift JS files found under src/GameServer.
- Data audit: Manor 190 seeds/32-24-32-36-30-20-16, 246 extractable rows, 18 diamond NPCs/18 recipes audited in oracle-vectors/manor-fishing-rift.json.
- Gap status: `open`
- Issue: [#348](https://github.com/TON14/L2Solo/issues/348)
- Cross domains: D2
- Plan: Manor/fishing/extractable/diamond cores unwired and diamond link dead (issue 348); fishing activity and Rift passage authority-blocked (issue 350/348); stale JS sow divergence R-D6-1 recorded.

##### `clan.creation_requirements` - Clan creation requirements and initial clan state

- Rule mapping: registry rule `clan.creation_requirements`
- Area: Clans and alliances
- In scope: yes
- Formula: A character may create a clan iff level >= 10, clanId == 0, the trimmed name validates 2..16 ASCII alphanumeric and is unique case-insensitively, and no create/join cooldown is active; the new clan has level 0, the creator is leader with privileges 2047, and join/create expiries reset to 0.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-clan-core membership/privilege/war kernels and l2-server clan paths; row owner: cov-d67
- Public citations: `l2solo-js-clan-rules`, `l2solo-js-clan-service`, `l2solo-js-clan-bypass`, `l2solo-rust-c4-rules-core`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/clan-lifecycle.json`
- Rust implementation: pureCore: `crates/l2-clan-core/src/rules.rs::validate_clan_name`; runtime: `crates/l2-server/src/game_server/clan.rs::handle_bypass_clan`, `crates/l2-server/src/persistence.rs::create_clan`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Clan/ClanService.js`, `src/GameServer/Clan/ClanRules.js`, `src/GameServer/World/Generics/NpcBypasses/Clan.js`; symbols `canCreate`, `create`, `validateClanName`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `partial` - Hot create checks level >= 10, current clan and a case-insensitive unique name; it does not read clanCreateExpiryTime/clanJoinExpiryTime because the 24h cooldown is never written (issue 325).
- Issue: [#325](https://github.com/TON14/L2Solo/issues/325)
- Cross domains: D7
- Plan: Wire the join-cooldown read once issue 325 lands and add a TCP create/precondition test.

##### `clan.name_validation` - Clan name normalization and validation

- Rule mapping: registry rule `clan.name_validation`
- Area: Clans and alliances
- In scope: yes
- Formula: Trim JS whitespace/BOM, require UTF-16 length 2..16 and ASCII alphanumeric only; errors name_too_short / name_too_long / name_invalid; stored name is trimmed; uniqueness is case-insensitive.
- Model: Clean-room C4Spec model with 14 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-clan-core membership/privilege/war kernels and l2-server clan paths; row owner: cov-d67
- Public citations: `l2solo-js-clan-rules`, `l2solo-rust-c4-rules-core`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Clan.lean`; status `proven-component`; theorems `C4Spec.Proofs.Clan.nameValid_alpha`, `C4Spec.Proofs.Clan.nameValid_too_short`, `C4Spec.Proofs.Clan.nameValid_too_long`, `C4Spec.Proofs.Clan.nameValid_invalid_char`, `C4Spec.Proofs.Clan.nameValid_space_invalid`, `C4Spec.Proofs.Clan.nameValid_implies_length`, `C4Spec.Proofs.Clan.nameValid_implies_ascii`, `C4Spec.Proofs.Clan.nameLengthValid_two`, `C4Spec.Proofs.Clan.nameLengthValid_sixteen`, `C4Spec.Proofs.Clan.nameLengthValid_seventeen`, `C4Spec.Proofs.Clan.asciiAlnum_digit`, `C4Spec.Proofs.Clan.asciiAlnum_upper`, `C4Spec.Proofs.Clan.asciiAlnum_lower`, `C4Spec.Proofs.Clan.asciiAlnum_punct`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/clan-lifecycle.json`
- Rust implementation: pureCore: `crates/l2-clan-core/src/rules.rs::validate_clan_name`, `crates/l2-clan-core/src/rules.rs::normalize_name`; runtime: `crates/l2-server/src/game_server/clan.rs::handle_bypass_clan`, `crates/l2-server/src/game_server/living_world.rs::review_clans`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Clan/ClanRules.js`; symbols `normalizeName`, `validateClanName`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `closed` - Hot and cold paths both use the pure kernel; no divergence found. The JS trim()/BOM and UTF-16 length semantics are matched by normalize_name.
- Issue: none

##### `clan.member_limit` - C4 clan member limit by clan level

- Rule mapping: registry rule `clan.member_limit`
- Area: Clans and alliances
- In scope: yes
- Formula: memberLimit(level): <=0 -> 10, 1 -> 15, 2 -> 20, 3 -> 30, >=4/NaN -> 40; the leader counts and the limit is enforced on invite and on accept/commit.
- Model: Clean-room C4Spec model with 8 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-clan-core membership/privilege/war kernels and l2-server clan paths; row owner: cov-d67
- Public citations: `l2solo-js-clan-rules`, `l2solo-js-clan-service`, `l2solo-js-clan-invite`, `l2solo-rust-c4-rules-core`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Clan.lean`; status `proven-component`; theorems `C4Spec.Proofs.Clan.memberLimit_zero`, `C4Spec.Proofs.Clan.memberLimit_negative`, `C4Spec.Proofs.Clan.memberLimit_one`, `C4Spec.Proofs.Clan.memberLimit_two`, `C4Spec.Proofs.Clan.memberLimit_three`, `C4Spec.Proofs.Clan.memberLimit_four`, `C4Spec.Proofs.Clan.memberLimit_five`, `C4Spec.Proofs.Clan.memberLimit_bounds`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/clan-lifecycle.json`
- Rust implementation: pureCore: `crates/l2-clan-core/src/rules.rs::member_limit`; runtime: `crates/l2-server/src/game_server/clan.rs::on_request_join_pledge`, `crates/l2-server/src/game_server/clan.rs::on_request_answer_join_pledge`, `crates/l2-server/src/game_server/living_world.rs::review_clans`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Clan/ClanRules.js`, `src/GameServer/Clan/ClanService.js`, `src/GameServer/Clan/ClanInviteService.js`; symbols `memberLimit`, `canInvite`, `accept`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `partial` - Cold bot growth stops at member_limit, but hot invite/accept paths have no capacity check, so a player clan can exceed its C4 limit (issue 325).
- Issue: [#325](https://github.com/TON14/L2Solo/issues/325)
- Cross domains: D7
- Plan: Enforce member_limit on invite and in the transactional accept/commit path; add TCP capacity boundary tests.

##### `clan.invite_conditions` - Clan invite conditions and rejection order

- Rule mapping: registry rule `clan.invite_conditions`
- Area: Clans and alliances
- In scope: yes
- Formula: Requester in clan with CP_CL_JOIN_CLAN=1, target valid/not self/online, no clan-invite penalty, target clanless, target join cooldown expired, member count < memberLimit(level); C4/Lisvus target penalties precede capacity; codes no_clan/no_privilege/invalid_target/clan_invite_cooldown/target_has_clan/target_join_cooldown/clan_full.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-clan-core membership/privilege/war kernels and l2-server clan paths; row owner: cov-d67
- Public citations: `l2solo-js-clan-service`, `l2solo-js-clan-invite`, `l2solo-js-clan-request-join`, `l2solo-js-clan-rules`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/clan-lifecycle.json`
- Rust implementation: pureCore: `crates/l2-clan-core/src/rules.rs::member_limit`; runtime: `crates/l2-server/src/game_server/clan.rs::on_request_join_pledge`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Clan/ClanService.js`, `src/GameServer/Clan/ClanInviteService.js`, `src/GameServer/Network/Request/RequestJoinPledge.js`; symbols `canInvite`, `notifyRejection`, `RequestJoinPledge`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `partial` - Hot invite checks only privilege, non-self and target clan 0; it does not enforce capacity, cooldown, penalty or dissolving checks, and bot targets cannot accept (issue 325).
- Issue: [#325](https://github.com/TON14/L2Solo/issues/325)
- Cross domains: D7
- Plan: Implement an ordered can_invite predicate with rejection codes and wire it into the join request path; decide bot-invite scope.

##### `clan.join_cooldown` - 24h clan join cooldown on leave/oust

- Rule mapping: registry rule `clan.join_cooldown`
- Area: Clans and alliances
- In scope: yes
- Formula: Removing a member sets clanJoinExpiryTime = now + 86,400,000 ms; the character cannot join or create a clan while it is active; success clears it; create expiry is reset-only.
- Model: Clean-room C4Spec model with 2 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-clan-core membership/privilege/war kernels and l2-server clan paths; row owner: cov-d67
- Public citations: `l2solo-js-clan-rules`, `l2solo-js-clan-service`, `l2solo-js-clan-invite`, `l2solo-js-clan-request-withdraw`, `l2solo-js-clan-request-oust`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Clan.lean`; status `proven-component`; theorems `C4Spec.Proofs.Clan.joinCooldownMs_eq`, `C4Spec.Proofs.Clan.joinCooldownMs_hours`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/clan-lifecycle.json`
- Rust implementation: runtime: `crates/l2-server/src/persistence.rs::remove_clan_member`, `crates/l2-server/src/persistence.rs::dissolve_clan`, `crates/l2-server/src/game_server/clan.rs::on_request_withdrawal_pledge`, `crates/l2-server/src/game_server/clan.rs::on_request_oust_pledge_member`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Clan/ClanRules.js`, `src/GameServer/Clan/ClanService.js`, `src/GameServer/Clan/ClanInviteService.js`, `src/Database.js`; symbols `JOIN_COOLDOWN_MS`, `removeMemberById`, `notifyRejection`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `partial` - Native never writes a future clanJoinExpiryTime on leave/oust or dissolve; removed players can rejoin or create immediately (issue 325).
- Issue: [#325](https://github.com/TON14/L2Solo/issues/325)
- Cross domains: D7
- Plan: Write now+24h on removal, read it in create/invite/accept, clear on join, and add boundary tests.

##### `clan.invite_acceptance` - Clan invite acceptance revalidation and commit

- Rule mapping: registry rule `clan.invite_acceptance`
- Area: Clans and alliances
- In scope: yes
- Formula: answer=1 accepts; decline sends ActionFailed to the requestor; commit revalidates inviter clan/privilege, target clanless, capacity and cooldown; success sets privileges 0, expiries 0 and broadcasts membership packets; pending invite is single-use; JS auto-accepts bot targets.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-clan-core membership/privilege/war kernels and l2-server clan paths; row owner: cov-d67
- Public citations: `l2solo-js-clan-invite`, `l2solo-js-clan-request-answer`, `l2solo-js-clan-service`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/clan-lifecycle.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/clan.rs::on_request_answer_join_pledge`, `crates/l2-server/src/persistence.rs::add_clan_member`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Clan/ClanInviteService.js`, `src/GameServer/Network/Request/RequestAnswerJoinPledge.js`; symbols `accept`, `RequestAnswerJoinPledge`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `partial` - Native rechecks only the requestor clan and privilege; it does not revalidate capacity/cooldown/dissolving and has no bot auto-accept or equivalent rejection messages (issue 325).
- Issue: [#325](https://github.com/TON14/L2Solo/issues/325)
- Cross domains: D2
- Plan: Add transactional revalidation predicate and vectors; extend the live clan TCP test with invite/accept and decline.

##### `clan.membership_exit` - Voluntary leave and leader oust

- Rule mapping: registry rule `clan.membership_exit`
- Area: Clans and alliances
- In scope: yes
- Formula: Voluntary leave and leader oust: any non-leader member may leave; the leader must dissolve. Oust is leader-only by name (non-leader returns not_authorized), cannot target self and may remove offline members. Removal clears clanId/privileges/title, sets 24h join cooldown, and broadcasts list/info/appearance updates.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-clan-core membership/privilege/war kernels and l2-server clan paths; row owner: cov-d67
- Public citations: `l2solo-js-clan-service`, `l2solo-js-clan-request-withdraw`, `l2solo-js-clan-request-oust`, `l2solo-js-clan-request-power`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/clan-lifecycle.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/clan.rs::on_request_withdrawal_pledge`, `crates/l2-server/src/game_server/clan.rs::on_request_oust_pledge_member`, `crates/l2-server/src/persistence.rs::remove_clan_member`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Clan/ClanService.js`, `src/GameServer/Network/Request/RequestWithdrawalPledge.js`, `src/GameServer/Network/Request/RequestOustPledgeMember.js`; symbols `removeMember`, `removeMemberById`, `onRequestOustPledgeMember`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `partial` - Leader/self/offline rules and title clearing match; the 24h join cooldown is not written (issue 325).
- Issue: [#325](https://github.com/TON14/L2Solo/issues/325)
- Cross domains: D7
- Plan: Wire cooldown writes and add voluntary-leave/offline-oust tests; keep bot permanent-membership policy out of C4 scope.

##### `clan.dissolve` - Clan dissolve releases members and clears titles

- Rule mapping: registry rule `clan.dissolve`
- Area: Clans and alliances
- In scope: yes
- Formula: Only the leader may dissolve; JS refuses while the clan owns or bids on a clan hall; all members (online/offline) get clanId 0, privileges 0, title empty and expiries 0; the clan row is removed, no penalty is applied and the name becomes reusable; no 7-day dissolve timer in JS/native.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-clan-core membership/privilege/war kernels and l2-server clan paths; row owner: cov-d67
- Public citations: `l2solo-js-clan-service`, `l2solo-js-clan-bypass`, `l2solo-js-database`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/clan-lifecycle.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/clan.rs::handle_bypass_clan`, `crates/l2-server/src/persistence.rs::dissolve_clan`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Clan/ClanService.js`, `src/Database.js`; symbols `dissolve`, `dissolveClan`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `partial` - Native dissolve does not clear member title and cannot enforce the clan-hall ownership/bid block because hall state is absent (issue 349).
- Issue: [#325](https://github.com/TON14/L2Solo/issues/325)
- Cross domains: D7
- Plan: Clear title in dissolve and add the hall precondition once hall state lands; add dissolve vectors/tests.

##### `clan.privileges` - C4 clan privilege bitmask and set rules

- Rule mapping: registry rule `clan.privileges`
- Area: Clans and alliances
- In scope: yes
- Formula: Bits JOIN=1, GIVE_TITLE=2, VIEW_WAREHOUSE=4, MANAGE_CREST=8, CH_OPEN_DOOR=16, CS_OPEN_DOOR=128, CS_OTHER_RIGHTS=256, CS_DISMISS=512, CL_CLAN_WAR=1024, CP_ALL=2047; leader starts at 2047; only the leader may change privileges (not self, target member, non-negative integer masked with & CP_ALL); RequestPledgePower actions 1/2/3.
- Model: Clean-room C4Spec model with 4 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-clan-core membership/privilege/war kernels and l2-server clan paths; row owner: cov-d67
- Public citations: `l2solo-js-clan-rules`, `l2solo-js-clan-request-power`, `l2solo-js-clan-service`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Clan.lean`; status `proven-component`; theorems `C4Spec.Proofs.Clan.cpAll_eq`, `C4Spec.Proofs.Clan.cpAll_eq_pow`, `C4Spec.Proofs.Clan.maskPrivileges_le`, `C4Spec.Proofs.Clan.maskPrivileges_idempotent`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/clan-lifecycle.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/clan.rs::on_request_pledge_power`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Clan/ClanRules.js`, `src/GameServer/Network/Request/RequestPledgePower.js`, `src/GameServer/Clan/ClanService.js`; symbols `CP_ALL`, `CP_CL_JOIN_CLAN`, `setPrivileges`, `RequestPledgePower`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `partial` - JOIN/TITLE/CREST constants and actions 1/2/3 match; CS door/rights/dismiss and CL_CLAN_WAR gates are absent from the hot runtime because their features are unwired (issues 334/349).
- Issue: [#334](https://github.com/TON14/L2Solo/issues/334)
- Plan: Centralize the full privilege table in a pure kernel and wire it to war/hall/siege gates as those land.

##### `clan.title_and_crest` - Clan member title and crest constraints

- Rule mapping: registry rule `clan.title_and_crest`
- Area: Clans and alliances
- In scope: yes
- Formula: Title requires GIVE_TITLE=2, clan level >= 3, same-clan target, UTF-16 length <= 32; cleared on leave/oust/dissolve. Crest upload requires MANAGE_CREST=8, not dissolving, non-empty bytes <= 256 and level >= 3 (empty clears); stored crest id uses high range 0x10000000..=0x7fffffff; legacy 8x? BMP payloads are transcoded, other payloads pass through.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-clan-core membership/privilege/war kernels and l2-server clan paths; row owner: cov-d67
- Public citations: `l2solo-js-clan-service`, `l2solo-js-clan-request-crest`, `l2solo-js-clan-request-title`, `l2solo-js-response-index`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/clan-lifecycle.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/clan.rs::on_request_give_nick_name`, `crates/l2-server/src/game_server/clan.rs::on_request_set_pledge_crest`, `crates/l2-server/src/game_server/clan.rs::on_request_pledge_crest`, `crates/l2-server/src/persistence.rs::set_clan_crest`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Clan/ClanService.js`, `src/GameServer/Network/Request/RequestSetPledgeCrest.js`, `src/GameServer/Network/Request/RequestGiveNickName.js`; symbols `setMemberTitle`, `setSmallCrest`, `RequestSetPledgeCrest`, `RequestGiveNickName`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `partial` - Title/crest invite flows match JS; dissolve does not clear titles (issue 325) and the stricter player-managed observer crest flow is out of scope.
- Issue: [#325](https://github.com/TON14/L2Solo/issues/325)
- Cross domains: D2
- Plan: Add title-clear-on-dissolve assertion and keep existing title/crest vectors in oracle-vectors/clan-lifecycle.json.

##### `clan.level_requirements` - C4 clan level-up cost table and cap

- Rule mapping: registry rule `clan.level_requirements`
- Area: Clans and alliances
- In scope: yes
- Formula: Costs by current level (max 5): 0->1 30,000 SP + 650,000 Adena; 1->2 150,000 SP + 2,500,000 Adena; 2->3 500,000 SP + Proof of Blood 1419; 3->4 1,400,000 SP + Proof of Alliance 3874; 4->5 3,500,000 SP + Proof of Aspiration 3870; leader-only, not dissolving, no costs beyond level 5.
- Model: Clean-room C4Spec model with 15 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-clan-core membership/privilege/war kernels and l2-server clan paths; row owner: cov-d67
- Public citations: `l2solo-js-clan-rules`, `l2solo-js-clan-bypass`, `l2solo-js-clan-level-sp`, `l2solo-js-clan-alliance-rules`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Clan.lean`; status `proven-component`; theorems `C4Spec.Proofs.Clan.levelSp_zero`, `C4Spec.Proofs.Clan.levelSp_one`, `C4Spec.Proofs.Clan.levelSp_two`, `C4Spec.Proofs.Clan.levelSp_three`, `C4Spec.Proofs.Clan.levelSp_four`, `C4Spec.Proofs.Clan.levelSp_cap`, `C4Spec.Proofs.Clan.levelAdena_zero`, `C4Spec.Proofs.Clan.levelAdena_one`, `C4Spec.Proofs.Clan.levelAdena_two`, `C4Spec.Proofs.Clan.levelProofItem_two`, `C4Spec.Proofs.Clan.levelProofItem_three`, `C4Spec.Proofs.Clan.levelProofItem_four`, `C4Spec.Proofs.Clan.levelProofItem_zero`, `C4Spec.Proofs.Clan.maxClanLevel_eq`, `C4Spec.Proofs.Clan.levelCost_above_cap`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/clan-level.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/clan.rs::handle_bypass_clan`, `crates/l2-server/src/persistence.rs::set_clan_level`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Clan/ClanRules.js`, `src/GameServer/World/Generics/NpcBypasses/Clan.js`; symbols `LEVEL_REQUIREMENTS`, `levelUp`, `levelInfo`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `partial` - Entire player level-up flow is absent natively; cold bot simulation auto-levels by clamp(avg_level/6,0,8), ignores SP/Adena/items and exceeds the C4 level-5 cap (issue 326).
- Issue: [#326](https://github.com/TON14/L2Solo/issues/326)
- Cross domains: D7
- Plan: Implement pure cost table + state predicate and hot level-up 0->3 first, then 3->4/4->5 with Q501/Q503 once issue 327 lands; document or align cold bot leveling.

##### `clan.level_up_cost` - Clan level-up SP/Adena/proof-item deduction and serialization

- Rule mapping: registry rule `clan.level_up_cost`
- Area: Clans and alliances
- In scope: yes
- Formula: Leader-only; require SP >= cost, Adena >= cost and required proof item present; deduct SP/Adena and consume the item atomically once (duplicate clicks serialized), persist level with SP, broadcast PledgeShowInfoUpdate and reject at the level-5 cap; failure leaves no partial spend.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-clan-core membership/privilege/war kernels and l2-server clan paths; row owner: cov-d67
- Public citations: `l2solo-js-clan-bypass`, `l2solo-js-clan-level-sp`, `l2solo-js-clan-rules`, `l2solo-js-clan-alliance-rules`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/clan-level.json`
- Rust implementation: pureCore: `crates/l2-clan-core/src/clan_rules_ext.rs::alliance_is_chest`; runtime: `crates/l2-server/src/persistence.rs::set_clan_level`, `crates/l2-server/src/game_server/living_world.rs::review_clans`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/World/Generics/NpcBypasses/Clan.js`, `src/GameServer/Clan/ClanLevelSpRepository.js`; symbols `spendLevelCost`, `levelUp`, `check`, `spend`, `publish`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `partial` - Absent natively; Q501/Q503 proof-item delivery depends on the unregistered clan quest runtimes (issues 326/327).
- Issue: [#326](https://github.com/TON14/L2Solo/issues/326)
- Cross domains: D7
- Plan: Add pure cost/conservation kernel and vectors; implement the transaction once level-up lands; test duplicate/rollback and cap-5.

##### `alliance.identity_and_relations` - Alliance identity, ally display and same-alliance refusal

- Rule mapping: registry rule `alliance.identity_and_relations`
- Area: Clans and alliances
- In scope: yes
- Formula: allyId/allyName/allyCrestId are carried on the clan record and displayed in PledgeShowInfoUpdate, PledgeShowMemberListAll, UserInfo and CharInfo; same-alliance clans cannot declare war; a clan owning a castle or whose alliance contains a castle owner counts as a castle clan for Seven Signs Dawn eligibility; no general ally chat/management in JS/native.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-clan-core membership/privilege/war kernels and l2-server clan paths; row owner: cov-d67
- Public citations: `l2solo-js-clan-alliance-rules`, `l2solo-js-seven-signs-dialog`, `l2solo-js-clan-wars-doc`, `l2solo-js-response-index`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/clan-war.json`
- Rust implementation: runtime: `crates/l2-server/src/persistence.rs::clan_by_id`, `crates/l2-server/src/game_server/clan.rs::build_pledge_info_packet`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Clan/ClanAllianceRules.js`, `src/GameServer/Events/SevenSigns/Dialog.js`; symbols `ITEMS`, `SP_REWARD`, `castle`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `partial` - Ally columns and display are wired and dormant (empty); same-alliance war refusal exists only in the unwired pure kernel; Seven Signs castle/ally lookup is absent natively (issues 334/333).
- Issue: [#334](https://github.com/TON14/L2Solo/issues/334)
- Cross domains: D5, D7
- Plan: Add ally-display and same-alliance refusal vectors (done) and wire them with player war/Seven Signs join; add a non-zero ally TCP test.

##### `alliance.management` - General alliance management (formation, invite, leave, dissolve, cap)

- Rule mapping: registry rule `alliance.management`
- Area: Clans and alliances
- In scope: yes
- Formula: C4 alliance formation/invite/leave/dissolve, alliance leader/crest, ally chat and relation bits, and any size cap are unimplemented in pre-cutover JS and native; public C4-era sources disagree on the maximum allied clans (3/5/12), so the canonical limit and management rules are authority-blocked.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-clan-core membership/privilege/war kernels and l2-server clan paths; row owner: cov-d67
- Public citations: `l2solo-js-clan-alliance-rules`, `l2solo-js-clan-service`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/clan-war.json`
- Rust implementation: none
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Clan/ClanAllianceRules.js`, `src/GameServer/Clan/ClanService.js`; symbols `SP_REWARD`, `canInvite`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `open` - No general alliance request/handler or state in JS/native; only ally display columns and the Q501 quest exist. Authority audit required before modelling a cap (R-D6-4).
- Issue: [#349](https://github.com/TON14/L2Solo/issues/349)
- Cross domains: D7
- Plan: Pin C4/Lisvus/Mobius alliance rules and size limits; model identity/relations/size invariants with vectors and implement management if scoped (issue 349).

##### `clan_war.declaration_requirements` - Clan-war declaration predicate and refusal order

- Rule mapping: registry rule `clan_war.declaration_requirements`
- Area: Clan wars
- In scope: yes
- Formula: Declare iff both clans exist, not self, not same non-zero alliance, neither dissolving, declarer and target clan level >= 3, outgoing declarations < 30, requester leader or CL_CLAN_WAR=1024; autonomous declarations require >= 15 members on both sides and an autonomous reply requires >= 15 only in the responding clan; manual L2Solo player declarations have no member minimum (R-D6-2); refusal codes clan_not_found/own_clan/same_alliance/clan_dissolving/clan_level/clan_members(autonomous)/war_limit.
- Model: Clean-room C4Spec model with 13 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-clan-core clan_rules_ext war kernels and l2-server client_requests/clan relation paths; row owner: cov-d67
- Public citations: `l2solo-js-clan-wars-doc`, `l2solo-js-clan-war-rules`, `l2solo-js-clan-war-runtime`, `l2solo-rust-c4-rules-core`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Clan.lean`; status `proven-component`; theorems `C4Spec.Proofs.Clan.warDeclarationAllowed_implies_level`, `C4Spec.Proofs.Clan.warDeclarationAllowed_implies_target_level`, `C4Spec.Proofs.Clan.warDeclarationAllowed_implies_limit`, `C4Spec.Proofs.Clan.warDeclarationAllowed_implies_not_allied`, `C4Spec.Proofs.Clan.warDeclarationAllowed_implies_not_dissolving`, `C4Spec.Proofs.Clan.warDeclarationAllowed_implies_privilege`, `C4Spec.Proofs.Clan.warDeclarationAllowed_manual_no_member_min`, `C4Spec.Proofs.Clan.warCanWage_iff`, `C4Spec.Proofs.Clan.warCanWage_fifteen`, `C4Spec.Proofs.Clan.warCanWage_fourteen`, `C4Spec.Proofs.Clan.sameAlliance_zero_left`, `C4Spec.Proofs.Clan.sameAlliance_same`, `C4Spec.Proofs.Clan.sameAlliance_blocks_war`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/clan-war.json`
- Rust implementation: pureCore: `crates/l2-clan-core/src/clan_rules_ext.rs::war_declaration`, `crates/l2-clan-core/src/clan_rules_ext.rs::war_can_wage`, `crates/l2-clan-core/src/clan_rules_ext.rs::war_relation`; runtime: `crates/l2-server/src/game_server/client_requests.rs::on_clan_war_request`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Clan/ClanWarRules.js`, `src/GameServer/Clan/CLAN_WARS.md`, `src/GameServer/Clan/ClanWarRuntime.js`; symbols `declaration`, `canWage`, `relation`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `partial` - Player RequestStartPledgeWar/StopPledgeWar always fail natively and the pure predicate has no caller; cold bot pairing ignores level/ally/limit and caps at two wars (issue 334). Manual member-minimum divergence is recorded, not silently switched.
- Issue: [#334](https://github.com/TON14/L2Solo/issues/334)
- Cross domains: D5, D1
- Plan: Pin Lisvus/Mobius ClanWar manual member minimum and period (R-D6-2/R-D6-3); add a player war state store and wire declaration/withdrawal with TCP tests.

##### `clan_war.direction_and_state` - Directed clan-war declaration state, relation and revision

- Rule mapping: registry rule `clan_war.direction_and_state`
- Area: Clan wars
- In scope: yes
- Formula: Declarations are directed fromClanId -> toClanId with active/revision and append-only history; per-pair relation is outgoing/incoming/mutual/neutral with revision = max(out,in); accepting = declaring back; withdrawing one side leaves the other; a war does not end when the roster shrinks; dissolving/removing a clan closes its declarations; commands 88/89/90 list outgoing/incoming/mutual; cold SimClan mutual pairing is a simulation approximation, not a C4 state model.
- Model: Clean-room C4Spec model with 16 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-clan-core clan_rules_ext war kernels and l2-server client_requests/clan relation paths; row owner: cov-d67
- Public citations: `l2solo-js-clan-wars-doc`, `l2solo-js-clan-war-runtime`, `l2solo-js-clan-war-rules`, `l2solo-js-clan-request-join`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Clan.lean`; status `proven-component`; theorems `C4Spec.Proofs.Clan.warBits_neutral`, `C4Spec.Proofs.Clan.warBits_incoming_only`, `C4Spec.Proofs.Clan.warBits_outgoing`, `C4Spec.Proofs.Clan.warBits_mutual`, `C4Spec.Proofs.Clan.warBits_outgoing_eq`, `C4Spec.Proofs.Clan.warBits_mutual_eq`, `C4Spec.Proofs.Clan.warBits_no_nondeclaration`, `C4Spec.Proofs.Clan.warBits_declared_set`, `C4Spec.Proofs.Clan.warBits_mutual_set`, `C4Spec.Proofs.Clan.warRelationName_neutral`, `C4Spec.Proofs.Clan.warRelationName_outgoing`, `C4Spec.Proofs.Clan.warRelationName_incoming`, `C4Spec.Proofs.Clan.warRelationName_mutual`, `C4Spec.Proofs.Clan.warRevision_eq_max`, `C4Spec.Proofs.Clan.warRevision_ge_left`, `C4Spec.Proofs.Clan.warRevision_ge_right`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/clan-war.json`
- Rust implementation: pureCore: `crates/l2-clan-core/src/clan_rules_ext.rs::war_relation`, `crates/l2-clan-core/src/clan_rules_ext.rs::war_key`, `crates/l2-clan-core/src/clan_rules_ext.rs::war_pair_key`; runtime: `crates/l2-server/src/game_server/client_requests.rs::on_clan_war_request`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Clan/ClanWarRuntime.js`, `src/GameServer/Clan/ClanWarRules.js`, `src/GameServer/Clan/CLAN_WARS.md`; symbols `relation`, `key`, `pairKey`, `transition`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `partial` - No player war state/store; commands 88-90 are stubbed and observer declarations are empty; cold sim pushes mutual declarations only (issue 334).
- Issue: [#334](https://github.com/TON14/L2Solo/issues/334)
- Cross domains: D5, D1
- Plan: Design a minimal directed war state/store with revision/history; wire commands 88-90, observer and relation bits; feed D5 kill/flag and D1 quartering.

##### `clan_war.relation_bits` - Viewer-relative clan-war RelationChanged bits

- Rule mapping: registry rule `clan_war.relation_bits`
- Area: Clan wars
- In scope: yes
- Formula: Outgoing declaration contributes 0x10000 from the viewer perspective; mutual war adds 0x08000 giving 0x18000; incoming-only adds nothing; 0x04000 is not the C4 declaration bit; a declared war (unilateral or mutual) allows white-target force-attack/auto-attackable per D5 semantics; cold bots currently emit 0x18000 whenever at_war_with is symmetric.
- Model: Clean-room C4Spec model with 16 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-clan-core clan_rules_ext war kernels and l2-server client_requests/clan relation paths; row owner: cov-d67
- Public citations: `l2solo-js-clan-wars-doc`, `l2solo-js-clan-war-runtime`, `l2solo-js-castle-siege`, `l2solo-rust-c4-rules-core`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Clan.lean`; status `proven-component`; theorems `C4Spec.Proofs.Clan.warBits_neutral`, `C4Spec.Proofs.Clan.warBits_incoming_only`, `C4Spec.Proofs.Clan.warBits_outgoing`, `C4Spec.Proofs.Clan.warBits_mutual`, `C4Spec.Proofs.Clan.warBits_outgoing_eq`, `C4Spec.Proofs.Clan.warBits_mutual_eq`, `C4Spec.Proofs.Clan.warBits_no_nondeclaration`, `C4Spec.Proofs.Clan.warBits_declared_set`, `C4Spec.Proofs.Clan.warBits_mutual_set`, `C4Spec.Proofs.Clan.warRelationName_neutral`, `C4Spec.Proofs.Clan.warRelationName_outgoing`, `C4Spec.Proofs.Clan.warRelationName_incoming`, `C4Spec.Proofs.Clan.warRelationName_mutual`, `C4Spec.Proofs.Clan.warRevision_eq_max`, `C4Spec.Proofs.Clan.warRevision_ge_left`, `C4Spec.Proofs.Clan.warRevision_ge_right`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/clan-war.json`
- Rust implementation: pureCore: `crates/l2-clan-core/src/clan_rules_ext.rs::war_relation`; runtime: `crates/l2-server/src/game_server/clan.rs::relation_mask_for_target`, `crates/l2-server/src/game_server/clan.rs::broadcast_relation_changed_for`, `crates/l2-server/src/game_server/bot_visibility.rs::relation_changed_from`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Clan/CLAN_WARS.md`, `src/GameServer/Clan/ClanWarRuntime.js`; symbols `announce`, `between`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `partial` - Player-side war bits are absent (tied to issues 334); cold bot path sets mutual bits only for symmetric state; D5 owns the general mask/auto-attackable semantics and D6 supplies per-viewer war bits.
- Issue: [#334](https://github.com/TON14/L2Solo/issues/334)
- Cross domains: D5
- Plan: Add a pure per-viewer war-bit function + vectors and wire it into player relation emission once player war state lands; coordinate with D5.

##### `clan_war.quartering_input` - Outgoing clan-war declaration as the death-penalty quartering input

- Rule mapping: registry rule `clan_war.quartering_input`
- Area: Clan wars
- In scope: yes
- Formula: A death is quartered when the killer clan has an outgoing declaration against the victim clan (mutual war not required), and/or the death is a Seven Signs festival death; summons/pets use their owner; this outgoing predicate is D6 input to D1 DeathPenaltyContext (clanWar/festival) and quartering.
- Model: Clean-room C4Spec model with 4 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-clan-core clan_rules_ext war kernels and l2-server client_requests/clan relation paths; row owner: cov-d67
- Public citations: `l2solo-js-clan-wars-doc`, `l2solo-js-clan-war-runtime`, `l2solo-js-death-experience`, `l2solo-js-die`, `l2solo-rust-c4-rules-verified`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Clan.lean`; status `proven-component`; theorems `C4Spec.Proofs.Clan.outgoingDeclarationQuarters_iff`, `C4Spec.Proofs.Clan.outgoingDeclarationQuarters_true`, `C4Spec.Proofs.Clan.outgoingDeclarationQuarters_false`, `C4Spec.Proofs.Clan.warDeclarationAllowed_implies_level`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/clan-war.json`
- Rust implementation: pureCore: `crates/l2-clan-core/src/clan_rules_ext.rs::war_relation`, `crates/l2-c4-rules-verified/src/lib.rs::death_exp_loss_bps`; runtime: `crates/l2-server/src/game_server/death.rs::on_player_died`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Actor/Generics/Die.js`, `src/GameServer/Clan/ClanWarRuntime.js`, `src/GameServer/Progression/DeathExperience.js`; symbols `onDie`, `between`, `calculateLoss`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `partial` - D1 owns the penalty formula and derivation (issue 295); M2-2 wires outgoing SimClan declarations for quartering, but there is no player war state (issue 334) and festival has no participant model (issue 333).
- Issue: [#295](https://github.com/TON14/L2Solo/issues/295)
- Cross domains: D1, D5
- Plan: Wire D6 outgoing predicate into D1 derivation once player war state and festival participation exist; add cross-check vectors with D1 quartering.

##### `clan_war.period_and_cooldown` - Clan-war duration, phases and redeclaration cooldown (authority blocked)

- Rule mapping: registry rule `clan_war.period_and_cooldown`
- Area: Clan wars
- In scope: yes
- Formula: C4/Lisvus automatic war duration, phases and redeclaration cooldown are unresolved. Pre-cutover JS has no automatic war expiry or period; bot policy adds configurable timers (redeclare 6h, quiet withdraw 1h, operation 15min) that are simulation policy; public C4-era descriptions mention finite phases with varying values. No numbers are chosen without pinned Lisvus/Mobius ClanWar.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-clan-core clan_rules_ext war kernels and l2-server client_requests/clan relation paths; row owner: cov-d67
- Public citations: `l2solo-js-clan-war-config`, `l2solo-js-clan-war-policy`, `l2solo-js-clan-war-director`, `l2solo-js-clan-war-combat`, `l2solo-js-clan-wars-doc`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/clan-war.json`
- Rust implementation: none
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Clan/ClanWarConfig.js`, `src/GameServer/Clan/ClanWarPolicy.js`, `src/GameServer/Clan/ClanWarDirector.js`; symbols `redeclareCooldownMs`, `quietWithdrawMs`, `operationMs`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `open` - Unresolved authority (R-D6-3): if C4 requires finite war periods, current JS/native are wrong; if wars persist until withdrawal, bot timers remain simulation-only. No automatic expiry exists in Rust or pre-cutover JS.
- Issue: [#334](https://github.com/TON14/L2Solo/issues/334)
- Cross domains: D5
- Plan: Pin Lisvus/Mobius ClanWar duration/cooldown; decide canonical; if finite, add a pure state/clock invariant and vectors; keep bot timers out-of-scope (issue 334).

##### `siege.registration_eligibility` - Siege registration eligibility and defender approval

- Rule mapping: registry rule `siege.registration_eligibility`
- Area: Sieges, castles and clan halls
- In scope: yes
- Formula: Only a clan leader of level >= MIN_CLAN_LEVEL=4 may change registration; registration is open while no siege is active and now + applicationLead < startsAt; owner is automatically a defender; attacker registration is refused if the clan already owns another castle; defender registration is not blocked by owning another castle and is a pending request approved by a player owner; cancel removes the clan registration.
- Model: Clean-room C4Spec model with 11 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-siege-core rules/manor/catalog data and l2-server siege/castle/clan-hall paths; row owner: cov-d67
- Public citations: `l2solo-js-siege-rules`, `l2solo-js-castle-siege`, `l2solo-js-siege-herald`, `l2solo-js-siege-player`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Siege.lean`; status `proven-component`; theorems `C4Spec.Proofs.Siege.registrationOpen_before`, `C4Spec.Proofs.Siege.registrationOpen_at_close`, `C4Spec.Proofs.Siege.registrationOpen_after_close`, `C4Spec.Proofs.Siege.registrationOpen_active`, `C4Spec.Proofs.Siege.registrationOpen_no_lead`, `C4Spec.Proofs.Siege.canRegister_leader_level4`, `C4Spec.Proofs.Siege.canRegister_level3`, `C4Spec.Proofs.Siege.canRegister_nonleader`, `C4Spec.Proofs.Siege.canRegister_no_clan`, `C4Spec.Proofs.Siege.canRegister_owns_another`, `C4Spec.Proofs.Siege.canRegister_after_close`, `C4Spec.Proofs.Siege.canRegister_defender_owns_another`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/siege-rules.json`
- Rust implementation: pureCore: `crates/l2-siege-core/src/rules.rs::first_window`, `crates/l2-siege-core/src/rules.rs::next_start_at`, `crates/l2-siege-core/src/rules.rs::settings`; runtime: `crates/l2-server/src/game_server/siege.rs::build_view`, `crates/l2-server/src/game_server/siege.rs::castle_owner_id_for_clan`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Siege/Rules.js`, `src/GameServer/Siege/CastleSiege.js`, `src/GameServer/Siege/Herald.js`; symbols `apply`, `schedule`, `MIN_CLAN_LEVEL`, `render`, `handle`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `partial` - Native accepts attacker/cancel for a leader level 4 before close, but defender always answers unavailable, there is no approve/pending state and no attacker-owns-another-castle check at registration (issue 334).
- Issue: [#334](https://github.com/TON14/L2Solo/issues/334)
- Cross domains: D1, D2
- Plan: Implement defender pending/approve and the another-castle check; align with capture/ownership state and add TCP herald tests.

##### `siege.side_and_participant` - Siege side and participant derivation

- Rule mapping: registry rule `siege.side_and_participant`
- Area: Sieges, castles and clan halls
- In scope: yes
- Formula: side(owner, clan, registration, hasBattle, originalOwner, formerOwner): clan 0 -> none; owner -> defender; registered attacker or former owner -> attacker; registered defender while no battle or originalOwner == owner -> defender; registered defender after an ownership change -> attacker; else none. participant: siege active, inside battlefield, holds a side, and an attacker must not own another castle.
- Model: Clean-room C4Spec model with 8 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-siege-core rules/manor/catalog data and l2-server siege/castle/clan-hall paths; row owner: cov-d67
- Public citations: `l2solo-js-siege-rules`, `l2solo-js-castle-siege`, `l2solo-js-siege-runtime`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Siege.lean`; status `proven-component`; theorems `C4Spec.Proofs.Siege.side_zero_clan`, `C4Spec.Proofs.Siege.side_owner`, `C4Spec.Proofs.Siege.side_registered_attacker`, `C4Spec.Proofs.Siege.side_former_owner`, `C4Spec.Proofs.Siege.side_defender_no_battle`, `C4Spec.Proofs.Siege.side_defender_original_owner`, `C4Spec.Proofs.Siege.side_defender_after_change`, `C4Spec.Proofs.Siege.side_neutral`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/siege-rules.json`
- Rust implementation: pureCore: `crates/l2-siege-core/src/rules.rs::side`; runtime: `crates/l2-server/src/game_server/siege.rs::siege_side`, `crates/l2-server/src/game_server/siege.rs::active_siege_participant`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Siege/Rules.js`, `src/GameServer/Siege/CastleSiege.js`, `src/GameServer/Siege/Runtime.js`; symbols `side`, `participant`, `admitsCharacter`, `enemySiege`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `partial` - Runtime duplicates a simpler siege_side and CastleState lacks battle/originalOwner/formerOwners, so the mid-siege ownership-change branches are unreachable; bot/garrison admission is absent (issue 334).
- Issue: [#334](https://github.com/TON14/L2Solo/issues/334)
- Cross domains: D5, D1
- Plan: Unify runtime on the pure side function, add battle fields (originalOwner/formerOwners/captured/takeover) and an admission subset; add mid-battle ownership tests.

##### `siege.relation_bits` - Viewer-relative siege RelationChanged contributions

- Rule mapping: registry rule `siege.relation_bits`
- Area: Sieges, castles and clan halls
- In scope: yes
- Formula: For an active siege and participant actor: 0x200 participant, plus 0x400 if attacker; when the viewer is also a participant of the same active siege, add 0x1000 enemy when clans differ and at least one side is attacker, otherwise 0x800 ally; no bits when inactive/outside/non-participant; relation is viewer-dependent; D5 owns the generic mask/auto-attackable semantics.
- Model: Clean-room C4Spec model with 9 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-siege-core rules/manor/catalog data and l2-server siege/castle/clan-hall paths; row owner: cov-d67
- Public citations: `l2solo-js-siege-runtime`, `l2solo-js-castle-siege`, `l2solo-js-clan-wars-doc`, `l2solo-js-response-index`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Siege.lean`; status `proven-component`; theorems `C4Spec.Proofs.Siege.relationBits_inactive`, `C4Spec.Proofs.Siege.relationBits_nonparticipant`, `C4Spec.Proofs.Siege.relationBits_defender_no_viewer`, `C4Spec.Proofs.Siege.relationBits_attacker_no_viewer`, `C4Spec.Proofs.Siege.relationBits_defender_allied_viewer`, `C4Spec.Proofs.Siege.relationBits_defender_enemy_viewer`, `C4Spec.Proofs.Siege.relationBits_attacker_ally_viewer_defender`, `C4Spec.Proofs.Siege.relationBits_attacker_enemy_viewer_attacker`, `C4Spec.Proofs.Siege.relationBits_viewer_outside`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/siege-rules.json`
- Rust implementation: pureCore: `crates/l2-siege-core/src/rules.rs::side`; runtime: `crates/l2-server/src/game_server/siege.rs::relation_bits`, `crates/l2-server/src/game_server/siege.rs::siege_enemies`, `crates/l2-server/src/game_server/clan.rs::relation_mask_for_target`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Siege/Runtime.js`, `src/GameServer/Siege/CastleSiege.js`; symbols `relation`, `enemies`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `partial` - Hot player bits match JS on tested branches; no viewer-dependent ally/enemy matrix test in Rust, and missing former-owner/original-owner state can produce wrong side bits after ownership change (issue 334). packets.rs comment is stale.
- Issue: [#334](https://github.com/TON14/L2Solo/issues/334)
- Cross domains: D5
- Plan: Add viewer-dependent TCP matrix tests and null/former-owner scenarios; coordinate with D5 auto-attackable integration.

##### `siege.zone_and_territory` - Siege zone containment and tax territory grid

- Rule mapping: registry rule `siege.zone_and_territory`
- Area: Sieges, castles and clan halls
- In scope: yes
- Formula: Zone containment is bounds check [minX,minY,minZ,maxX,maxY,maxZ] plus odd-even point-in-polygon when polygon points exist; areas form a union. territoryCastleId(locX,locY) = table[(locX >> 15)+20, (locY >> 15)+18] over 87 sorted region cells mapping to castles 1..7; catalog data has 7 castles, 9 artifacts, 81 doors, 36 towers, 38 siege NPC templates, 7 guard skills.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-siege-core rules/manor/catalog data and l2-server siege/castle/clan-hall paths; row owner: cov-d67
- Public citations: `l2solo-js-siege-rules`, `l2solo-data-castle-services`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/siege-rules.json`
- Rust implementation: pureCore: `crates/l2-siege-core/src/rules.rs::contains_area`, `crates/l2-siege-core/src/rules.rs::contains_zone`, `crates/l2-siege-core/src/rules.rs::territory_castle_id`; runtime: `crates/l2-server/src/game_server/siege.rs::zone_contains`, `crates/l2-server/src/game_server/siege.rs::battlefield_for_castle`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Siege/Rules.js`, `data/World/c4_castle_services.json`; symbols `contains`, `territoryCastleId`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `partial` - territory_castle_id is used only by tests/D2 tax; hot runtime uses battlefield zones but not castleGrounds/headquarters/mercenary zones; data counts beyond Gludio doors/support are audited in vectors (issues 317/212).
- Issue: [#212](https://github.com/TON14/L2Solo/issues/212)
- Cross domains: D2
- Plan: Wire territory lookup to D2 tax once enabled; add zone/data audits for all 7 castles; keep polygon math tested-only.

##### `siege.artifacts_and_capture` - Artifact sealing and castle capture invariants

- Rule mapping: registry rule `siege.artifacts_and_capture`
- Area: Sieges, castles and clan halls
- In scope: yes
- Formula: Attackers capture by sealing every artifact of the castle: single-artifact castles seal immediately; multi-artifact castles require all seals by the same clan; seal requires registered attacker participant, clan leader level >= 4, artifact target, distance <= 120, LOS, breached outer/wall doors and required inner doors, and not already sealed by own clan. On final seal owner = clan, battle.captured = true, takeover++, former owner recorded, prior seals/doors/towers/entrants cleared, defender evicted; old owner regalia unequipped; no-owner resolution and end-of-siege with no attackers are handled.
- Model: Clean-room C4Spec model with 7 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-siege-core rules/manor/catalog data and l2-server siege/castle/clan-hall paths; row owner: cov-d67
- Public citations: `l2solo-js-castle-siege`, `l2solo-js-siege-player`, `l2solo-js-castle-services`, `l2solo-js-siege-rules`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Siege.lean`; status `proven-component`; theorems `C4Spec.Proofs.Siege.captureComplete_empty`, `C4Spec.Proofs.Siege.captureComplete_single_own`, `C4Spec.Proofs.Siege.captureComplete_single_other`, `C4Spec.Proofs.Siege.captureComplete_multi_own`, `C4Spec.Proofs.Siege.captureComplete_multi_mixed`, `C4Spec.Proofs.Siege.captureComplete_multi_other`, `C4Spec.Proofs.Siege.captureComplete_implies_all`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/siege-rules.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/living_world.rs::tick_sieges`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Siege/CastleSiege.js`, `src/GameServer/Siege/PlayerSiege.js`, `src/GameServer/Siege/CastleServices.js`; symbols `capture`, `finish`, `castFailure`, `buildHeadquarters`, `hitStructure`, `isRegalia`, `revalidateRegalia`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `open` - Entire player capture/ownership path is absent; cold bot capture sets owner when score > 0 at window end without battle state/artifacts/regalia/persistence (issue 334).
- Issue: [#334](https://github.com/TON14/L2Solo/issues/334)
- Cross domains: D1, D2, D4
- Plan: Implement battle state, artifact sealing and ownership transfer with the C4Spec capture/ownership invariants; coordinate D2 tax/observer and D1 restart; keep bot attack policy out-of-scope.

##### `siege.headquarters_and_siege_skills` - Headquarters placement and siege skill gates

- Rule mapping: registry rule `siege.headquarters_and_siege_skills`
- Area: Sieges, castles and clan halls
- In scope: yes
- Formula: Only registered attackers on an active battlefield may use siege skills 246 (Seal of Ruler), 247 (Headquarters), 13/299 (siege summons); 246/247 require clan leader level >= 4. HQ placement requires headquartersField containment, exclusion from noHeadquarters/castleGrounds, dry ground, one HQ per clan and none existing; flag HP is template-driven; destroying HQ records lastFallenFlag; attacker respawn at own live HQ flag; rival HQ flags gate bot attacks; 4079/4230 only affect doors with summon skill, LOS and range.
- Model: Clean-room C4Spec.Siege component model: hqPlacementAllowed(active, attacker, attackerLeader, leaderLevel4, inHqField, inNoHqArea, inCastleGrounds, onDryGround, existingHq) with 6 audited placement theorems (hqPlacement_allowed/not_attacker/no_hq_zone/castle_grounds/water/existing); skill legality/HQ item consume and flag HP remain oracle-tested runtime rules (sections C5/C8).
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-siege-core rules/manor/catalog data and l2-server siege/castle/clan-hall paths; row owner: cov-d67
- Public citations: `l2solo-js-castle-siege`, `l2solo-js-siege-runtime`, `l2solo-js-siege-rules`, `l2solo-js-siege-player`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Siege.lean`; status `proven-component`; theorems `C4Spec.Proofs.Siege.hqPlacement_allowed`, `C4Spec.Proofs.Siege.hqPlacement_not_attacker`, `C4Spec.Proofs.Siege.hqPlacement_no_hq_zone`, `C4Spec.Proofs.Siege.hqPlacement_castle_grounds`, `C4Spec.Proofs.Siege.hqPlacement_water`, `C4Spec.Proofs.Siege.hqPlacement_existing`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/siege-rules.json`
- Rust implementation: pureCore: `crates/l2-siege-core/src/rules.rs::SEAL`, `crates/l2-siege-core/src/rules.rs::HEADQUARTERS`; runtime: `crates/l2-server/src/game_server/siege.rs::active_siege_participant`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Siege/CastleSiege.js`, `src/GameServer/Siege/Runtime.js`, `src/GameServer/Siege/Rules.js`; symbols `buildHeadquarters`, `castFailure`, `hitStructure`, `SEAL`, `HEADQUARTERS`, `SIEGE_SUMMONS`, `SIEGE_WEAPON_SKILLS`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `open` - No HQ/flag/siege-skill runtime natively; skill data for 246/247/13/299/4079/4230 exists in D3 data but has no siege integration; item-consume details need skill-data audit (issue 334).
- Issue: [#334](https://github.com/TON14/L2Solo/issues/334)
- Cross domains: D3, D4
- Plan: Data-audit the skill item/count; implement with the capture slice and coordinate D3 skills/D4 geodata.

##### `siege.structures_and_guards` - Siege doors, towers, guards and breach state

- Rule mapping: registry rule `siege.structures_and_guards`
- Area: Sieges, castles and clan halls
- In scope: yes
- Formula: Doors have typed HP, group (outer/inner/wall/service), interior, invulnerable and defaultOpen flags; attackers damage doors only when attackable; wall doors require siege weapon skill (D3); damaged doors persist HP and open at 0; outer/wall opening sets outerBreached; artifacts require requiredDoors open; life towers have HP (5000 rebuild in JS) and dead towers gate guard respawn; guards respawn only if the nearest life tower is alive; guard leash 1800, guard heal target under 60%, guard skill 4027; owner cluster doors open/close by owner privileges; castle data: 81 doors, 36 towers, 38 NPC templates, 7 guard skills.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-siege-core rules/manor/catalog data and l2-server siege/castle/clan-hall paths; row owner: cov-d67
- Public citations: `l2solo-js-castle-siege`, `l2solo-js-siege-runtime`, `l2solo-js-castle-services`, `l2solo-data-castle-services`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/siege-rules.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/siege.rs::zone_contains`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Siege/CastleSiege.js`, `src/GameServer/Siege/Runtime.js`, `src/GameServer/Siege/Rules.js`; symbols `replaceDoors`, `refreshGuards`, `hitStructure`, `guardDied`, `canHarm`
- Data audit: Siege catalog census from l2-siege-core catalog data and data_content_regressions tests: 81 doors, 36 towers, 38 NPC templates, 7 guard skills; Gludio service door HP 316500 and outer door HP 633000; all non-Gludio service doors differ from 158250; 7 castles, 9 artifacts, 38 support/mercenary/gate rows in data/World/c4_castle_services.json (verified in oracle-vectors/siege-rules.json). Evidence: `verification/c4/oracle-vectors/siege-rules.json`
- Gap status: `partial` - No runtime door/tower/guard state; data audited partly (door HP and support MP); bot attack plan/readiness is simulation policy (issue 334/212).
- Issue: [#212](https://github.com/TON14/L2Solo/issues/212)
- Cross domains: D3, D4
- Plan: Complete the data audit for all door groups and guard/NPC templates; implement only with the capture slice; cross-link D3 combat.

##### `siege.castle_services_and_recovery` - Castle lord services, fees, regalia and recovery scope

- Rule mapping: registry rule `siege.castle_services_and_recovery`
- Area: Sieges, castles and clan halls
- In scope: yes
- Formula: Functions hp/mp/exp/teleport/support with fee-by-level tables and periods (daily; teleport weekly): HP {80:1000,120:1500,180:2250,240:3270,300:5166}, MP {5:2000,15:6500,30:13750,40:20000}, EXP {15:9000,25:15000,35:21000,50:30000}, teleport {1:7000,2:14000}, support {1:7000,2:21000,3:37000,4:52000}; level 0..300 with 0 disabling; expired functions are auto-renewed from treasury spendable for fee * missedPeriods (missedPeriods = floor((now - until) / period) + 1); if spendable does not cover that due total the function is deleted — castle renewal has no weekly-rent reserve (unlike clan-hall functions); exp recovery works in territory while hp/mp apply only inside castleGrounds; support buffs by tier 1-4 (Bless Shield 1243 L2=200MP/L6=400MP in tiers 2/3/4); regalia 6834-6840 for owner-clan members and crown 6841 for the lord only; mercenary ticket posting by lord in mercenaryZone within 60, not during siege; mass teleporter delay 30s if any life tower alive else 8min (D2 kernel).
- Model: Clean-room C4Spec.Siege component model: auto-renew affordability (autoRenewAllowed), unaffordable renewal deletion (serviceDisable: spendable < due, with no weekly-rent reserve), mass teleporter delay (30s/480s), regalia goods/crown permissions and mercenary posting; runtime f64/treasury/data tables remain pinned by oracle vectors and no Aeneas refinement is claimed.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-siege-core rules/manor/catalog data and l2-server siege/castle/clan-hall paths; row owner: cov-d67
- Public citations: `l2solo-js-castle-services`, `l2solo-js-castle-finance`, `l2solo-js-castle-siege`, `l2solo-data-castle-services`, `l2solo-rust-economy-verified`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Siege.lean`; status `proven-component`; theorems `C4Spec.Proofs.Siege.massTeleporterDelay_towers_alive`, `C4Spec.Proofs.Siege.massTeleporterDelay_towers_dead`, `C4Spec.Proofs.Siege.autoRenew_exact`, `C4Spec.Proofs.Siege.autoRenew_short`, `C4Spec.Proofs.Siege.serviceDisable_short`, `C4Spec.Proofs.Siege.serviceDisable_exact`, `C4Spec.Proofs.Siege.regalia_goods_member`, `C4Spec.Proofs.Siege.regalia_goods_nonmember`, `C4Spec.Proofs.Siege.regalia_crown_lord`, `C4Spec.Proofs.Siege.regalia_crown_member`, `C4Spec.Proofs.Siege.mercenary_lord_ok`, `C4Spec.Proofs.Siege.mercenary_nonlord`, `C4Spec.Proofs.Siege.mercenary_siege_active`, `C4Spec.Proofs.Siege.mercenary_far`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/siege-rules.json`
- Rust implementation: pureCore: `crates/l2-economy-verified/src/lib.rs::siege_mass_teleporter_delay_ms`; runtime: `crates/l2-server/src/game_server/siege.rs::build_view`, `crates/l2-server/src/game_server/siege.rs::active_siege_participant`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Siege/CastleServices.js`, `src/GameServer/Siege/CastleFinance.js`, `src/GameServer/Siege/CastleSiege.js`; symbols `setTax`, `recovery`, `refreshGuards`, `canWearRegalia`, `revalidateRegalia`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `open` - No castle service/treasury/recovery state; data not loaded; only support MP data and the tested mass-delay kernel exist; recovery multipliers are descoped in docs/testing (issues 212/297/334). Castle renewal deletes an unaffordable function (fee * missed periods) with no weekly-rent reserve; the 2-week reserve rule applies only to clan-hall functions (clan_hall.functions).
- Issue: [#212](https://github.com/TON14/L2Solo/issues/212)
- Cross domains: D2, D3
- Plan: Data-audit service tables, build pure permissions/tables and invariants, then implement after ownership persists; cross-link D2 tax/treasury, D2 mass delay, D3 recovery/buffs.

##### `siege.death_and_restart` - Siege death-penalty context and restart destination derivation

- Rule mapping: registry rule `siege.death_and_restart`
- Area: Sieges, castles and clan halls
- In scope: yes
- Formula: Derive siegeZone/siegeParticipant/killerSiegeNpc for death penalty from active siege state: participant when inside an active battlefield and holding a side; siegeZone when inside an active battlefield; killerSiegeNpc when the killer is a siege guard; D1 owns priority/formula (siege participant with playable or siege-NPC killer is no-penalty). Restart priority: attacker live own HQ flag, then defender mass platform (active) or defender castle (inactive), else town; evictInside moves non-allowed characters on start/capture.
- Model: Clean-room C4Spec model with 4 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-siege-core rules/manor/catalog data and l2-server siege/castle/clan-hall paths; row owner: cov-d67
- Public citations: `l2solo-js-siege-runtime`, `l2solo-js-castle-siege`, `l2solo-js-die`, `l2solo-js-death-experience`, `l2solo-js-restart-point`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Siege.lean`; status `proven-component`; theorems `C4Spec.Proofs.Siege.restart_hq`, `C4Spec.Proofs.Siege.restart_defender_active`, `C4Spec.Proofs.Siege.restart_defender_inactive`, `C4Spec.Proofs.Siege.restart_attacker_town`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/siege-rules.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/death.rs::on_player_died`, `crates/l2-server/src/game_server/siege.rs::active_siege_participant`, `crates/l2-server/src/game_server/interaction.rs::on_restart_point`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Siege/Runtime.js`, `src/GameServer/Siege/CastleSiege.js`, `src/GameServer/Actor/Generics/Die.js`; symbols `restartOptions`, `defenderDestination`, `evictInside`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `partial` - Runtime only restarts to town; death contexts are unwired (issue 295) and restartOptions/defenderDestination/evictInside are absent (issue 334); depends on C2 participant/zone state and D1 derivation.
- Issue: [#295](https://github.com/TON14/L2Solo/issues/295)
- Cross domains: D1, D4, D5
- Plan: After C2 state lands, wire death context inputs and restart options; add runtime tests; coordinate D1/D5.

##### `clan_hall.auction_and_rent` - Clan-hall auction, bid, rent and repossession

- Rule mapping: registry rule `clan_hall.auction_and_rent`
- Area: Sieges, castles and clan halls
- In scope: yes
- Formula: 27 halls (grade 1=3, grade 2=9, grade 3=15; towns Aden 6, Dion 3, Giran 5, Gludin 5, Gludio 4, Goddard 4), auctioneers 7767-7771, auction round duration 1 day; bid eligibility: clan level >= 2, not dissolving, leader, auction open and unowned, clan owns no hall, bid same hall+round if previous, safe integer >= minimumBid and > previous; debit difference from unreserved clan warehouse Adena; cancel returns floor(amount*0.9) and deletes the bid; settle highest amount, tie placedAt ASC then clanId ASC; ineligible bidders refunded; winner becomes owner with rentDueAt=now and serviceDueAt=now+DAY; no eligible bidder bumps round and next auction in 1 day; weekly rent paid for periods when spendable >= due, repossess when dueAt+WEEK <= now (owner cleared, round+1, functions cleared); service disable when spendable < due + 2*weeklyRent; ownership change closes doors/teleports non-owners; owner dissolve blocked while owning/bidding.
- Model: Clean-room C4Spec model with 17 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-siege-core rules/manor/catalog data and l2-server siege/castle/clan-hall paths; row owner: cov-d67
- Public citations: `l2solo-js-clan-hall-policy`, `l2solo-js-clan-hall-npc`, `l2solo-js-clan-hall-runtime`, `l2solo-js-clan-hall-repository`, `l2solo-js-clan-hall-doors`, `l2solo-data-clan-halls-catalog`, `l2solo-data-clan-halls-doors`, `l2solo-data-clan-hall-npcs`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Siege.lean`; status `proven-component`; theorems `C4Spec.Proofs.Siege.hallBid_allowed`, `C4Spec.Proofs.Siege.hallBid_level1`, `C4Spec.Proofs.Siege.hallBid_not_leader`, `C4Spec.Proofs.Siege.hallBid_owned`, `C4Spec.Proofs.Siege.hallBid_below_min`, `C4Spec.Proofs.Siege.hallBid_not_increase`, `C4Spec.Proofs.Siege.hallBid_increase`, `C4Spec.Proofs.Siege.hallCancelRefund_100`, `C4Spec.Proofs.Siege.hallCancelRefund_20000000`, `C4Spec.Proofs.Siege.hallCancelRefund_99`, `C4Spec.Proofs.Siege.hallCancelRefund_10`, `C4Spec.Proofs.Siege.hallCancelRefund_zero`, `C4Spec.Proofs.Siege.hallRent_payable`, `C4Spec.Proofs.Siege.hallRent_short`, `C4Spec.Proofs.Siege.hallRepossess_after_week`, `C4Spec.Proofs.Siege.hallRepossess_before_week`, `C4Spec.Proofs.Siege.hallRepossess_paid`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/clan-hall.json`
- Rust implementation: none
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/ClanHall/Policy.js`, `src/GameServer/ClanHall/Runtime.js`, `src/GameServer/ClanHall/Repository.js`, `data/ClanHalls/catalog.json`; symbols `AUCTION_DURATION`, `catalog`, `tick`, `applyRows`
- Data audit: Clan-hall data census: 27 halls (3 grade-1, 9 grade-2, 15 grade-3; Aden 6, Dion 3, Giran 5, Gludin 5, Gludio 4, Goddard 4), auctioneer ids 7767-7771, 58 doors in data/ClanHalls/doors.json, 34 NPCs in data/Npcs/clan_halls.json; verified in oracle-vectors/clan-hall.json. Evidence: `verification/c4/oracle-vectors/clan-hall.json`
- Gap status: `open` - Entire hall auction/rent state is absent natively; data/ClanHalls and NPC dialogs are unloaded/spawned without handlers; C4-vs-policy split for the 10% cancel fee and protected reserves is recorded (issue 349).
- Issue: [#349](https://github.com/TON14/L2Solo/issues/349)
- Cross domains: D2
- Plan: Pin C4/Lisvus auction/rent/cancel-fee tables; add a pure state/invariant model (vectors present) and then implement with tests once hall state is scoped (issue 349).

##### `clan_hall.functions` - Clan-hall managed functions, support tiers and regen

- Rule mapping: registry rule `clan_hall.functions`
- Area: Sieges, castles and clan halls
- In scope: yes
- Formula: Managed functions hp/mp/exp/support with fees and allowed levels by hall grade: HP {20:700,40:800,80:1000,100:1167,120:1500,140:1750,160:2000,180:2250,200:2500,220:3250,240:3750,260:4250,300:5167}, grade 1 levels [40,100,160], grade 2 [80,140,200,260], grade 3 [80,120,180,240,300]; MP fees {5:2000,10:3750,15:6500,25:11250,30:13750,40:20000}, levels grade1 [5,15,25], grade2 [5,15,30], grade3 [5,15,30,40]; EXP fees {5:3000,10:6000,15:9000,25:15000,30:18000,35:21000,40:23334,50:30000}, levels [1:5,15,30; 2:5,15,25,40; 3:15,25,35,50]; support fees {1:2500,2:5000,3:7000,4:11000,5:21000,6:36000,7:37000,8:52000}, levels [1:1,2,4; 2:3,4,5; 3:3,5,7,8]; set/disable requires manager NPC, owner clan, leader, paid service (serviceDueAt > now), a valid function/level for the hall grade and a non-null fee table entry; level 0 is a valid disable (fee 0, removes the function) and level > 0 must be in the grade's allowed list with a fee table entry; an out-of-range or grade-disallowed level returns invalid_function and leaves state unchanged; setting/disabling writes functionsJson only and never changes serviceDueAt (serviceDueAtDeltaMs 0); configure/upgrade error labels follow the JS codes where they exist (not_authorized, invalid_function, budget_reserved), while service_not_due and the manager-present check are coverage taxonomy labels (JS invokes configure from the manager NPC and does not re-check serviceDueAt during configure); support buffs from data/ClanHalls/support.json (8 tiers); regen multiplier 1 + fee/100 for hp/mp/exp; clan-hall service disable uses a 2-week rent reserve (spendable < due + 2*weeklyRent), unlike castle services; doors and leave teleport.
- Model: No Lean model: function fee/level tables, set/disable gating (including invalid_function for out-of-range/grade-disallowed levels and level-0 disable), support tiers and regen/doors behavior are pinned by oracle-vectors/clan-hall.json and data audits; the auction/rent/clan-hall C4Spec.Siege model is not claimed for the function tables. Error labels use JS codes where they exist (not_authorized, invalid_function, budget_reserved); service_not_due and manager-present checks are coverage taxonomy labels documented on the set-* vectors.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-siege-core rules/manor/catalog data and l2-server siege/castle/clan-hall paths; row owner: cov-d67
- Public citations: `l2solo-js-clan-hall-policy`, `l2solo-js-clan-hall-npc`, `l2solo-js-clan-hall-runtime`, `l2solo-js-clan-hall-services`, `l2solo-js-clan-hall-doors`, `l2solo-data-clan-halls-support`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/clan-hall.json`
- Rust implementation: none
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/ClanHall/Policy.js`, `src/GameServer/ClanHall/Npc.js`, `src/GameServer/ClanHall/Runtime.js`, `src/GameServer/ClanHall/Services.js`, `data/ClanHalls/support.json`; symbols `functions`, `handle`, `owned`, `effectFor`
- Data audit: Clan-hall support data: 8 tiers in data/ClanHalls/support.json with per-tier buff lists; function fee/level tables and set/disable validity (authorized, disable-level0, not-manager, not-owner, not-leader, service-due-expired, invalid-level, level-not-allowed-for-grade, reserve-buffer, reserve-covered) are audited in oracle-vectors/clan-hall.json; 58 hall doors in data/ClanHalls/doors.json. Evidence: `verification/c4/oracle-vectors/clan-hall.json`
- Gap status: `open` - No native hall functions/regen/doors state; skills 2040/2177 recall data exist only; recovery multipliers are descoped in docs/testing (issues 349/297). The set-invalid-level vector expects ok:false/invalid_function and no state change; a disable-level0 vector expects ok:true/enabled:false/fee:0; set actions leave serviceDueAt unchanged (serviceDueAtDeltaMs 0) because Repository.upgrade only writes functionsJson; a separate reserve vector pins the clan-hall 2-week rent reserve.
- Issue: [#349](https://github.com/TON14/L2Solo/issues/349)
- Cross domains: D3
- Plan: Data-audit support/doors tables, keep pure fee/permission/regen model and vectors, and implement after hall state; coordinate D3 recovery/regen (issue 349).

##### `seven_signs.cycle_periods` - Seven Signs cycle periods, transitions and carry-over

- Rule mapping: registry rule `seven_signs.cycle_periods`
- Area: Seven Signs
- In scope: yes
- Formula: Four periods PREPARE=0, COMPETE=1, RESULTS=2, VALIDATE=3; two-week cycle with Monday change hour (default 18:00) and a 15-minute prep/result pause (accelerated: min(15min, phase/20), week=phase); COMPETE->RESULTS computes winner/owners and distributes festival pots; VALIDATE->PREPARE increments cycle, resets winner/owners and clears records/best/certificates, retaining players with credit or bonus (side/seal reset, count kept). Native computes UTC boundaries and lazily catches up on interaction; pre-cutover JS uses local server time (R-D6-5).
- Model: Clean-room C4Spec model with 8 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server Seven Signs state/status paths and pre-cutover Events/SevenSigns rules; row owner: cov-d67
- Public citations: `l2solo-js-seven-signs-rules`, `l2solo-js-seven-signs`, `l2solo-js-game-time`, `l2solo-data-seven-signs`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/SevenSigns.lean`; status `proven-component`; theorems `C4Spec.Proofs.SevenSigns.nextPeriod_prepare`, `C4Spec.Proofs.SevenSigns.nextPeriod_compete`, `C4Spec.Proofs.SevenSigns.nextPeriod_results`, `C4Spec.Proofs.SevenSigns.nextPeriod_validate`, `C4Spec.Proofs.SevenSigns.pauseMs_normal`, `C4Spec.Proofs.SevenSigns.pauseMs_accel_10`, `C4Spec.Proofs.SevenSigns.pauseMs_accel_100`, `C4Spec.Proofs.SevenSigns.pauseMs_clamped`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/seven-signs.json`
- Rust implementation: pureCore: `crates/l2-server/src/game_server/seven_signs.rs::advance`, `crates/l2-server/src/game_server/seven_signs.rs::initialize`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Events/SevenSigns/Rules.js`, `src/GameServer/Events/SevenSigns/index.js`, `src/GameServer/World/GameTime.js`; symbols `initial`, `advance`, `pause`, `nextWeek`, `monday`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `partial` - Native period/advance/carry-over matches JS apart from UTC vs local-time boundaries and no periodic tick/persistence; no records/pots/certificates; cycle=1 in-memory (issue 333).
- Issue: [#333](https://github.com/TON14/L2Solo/issues/333)
- Cross domains: D1, D2, D4
- Plan: Decide host-local vs UTC boundary, add transition/carry-over tests and persistence/periodic advancement ownership; fix R-D6-5.

##### `seven_signs.standings_and_seals` - Seven Signs standings, seal stone split, festival points and seal owners

- Rule mapping: registry rule `seven_signs.standings_and_seals`
- Area: Seven Signs
- In scope: yes
- Formula: Per side: members = registered players; votes[seal]++; raw = sum of contribution points (stone count x value, not count); festival = sum of points[recordIndex] for settled records of that side (brackets 60/70/100/120/150); stones = round(500 * raw_side / (raw_dusk + raw_dawn or 1)); total = stones + festival; percent[seal] = round(100 * votes[seal] / (members or 1)); winner = 0 on tie, else Dusk/Dawn by higher total; owners[seal] = winner if winner != 0 and percent_winner[seal] >= (old_owner == winner ? 10 : 35), else 0; computed at COMPETE->RESULTS; draw yields no owners.
- Model: Clean-room C4Spec model with 18 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server Seven Signs state/status paths and pre-cutover Events/SevenSigns rules; row owner: cov-d67
- Public citations: `l2solo-js-seven-signs-rules`, `l2solo-js-seven-signs-status`, `l2solo-js-seven-signs-festival`, `l2solo-data-seven-signs`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/SevenSigns.lean`; status `proven-component`; theorems `C4Spec.Proofs.SevenSigns.stonesForTeam_zero_total`, `C4Spec.Proofs.SevenSigns.stonesForTeam_raw_zero`, `C4Spec.Proofs.SevenSigns.stonesForTeam_equal`, `C4Spec.Proofs.SevenSigns.stonesForTeam_one_one`, `C4Spec.Proofs.SevenSigns.stonesForTeam_one_two`, `C4Spec.Proofs.SevenSigns.stonesForTeam_one_three`, `C4Spec.Proofs.SevenSigns.stonesForTeam_two_three`, `C4Spec.Proofs.SevenSigns.stonesForTeam_three_two`, `C4Spec.Proofs.SevenSigns.stonesForTeam_three_six`, `C4Spec.Proofs.SevenSigns.stonesForTeam_half_rounds_up`, `C4Spec.Proofs.SevenSigns.ownerThreshold_retain`, `C4Spec.Proofs.SevenSigns.ownerThreshold_change`, `C4Spec.Proofs.SevenSigns.ownerForSeal_draw`, `C4Spec.Proofs.SevenSigns.ownerForSeal_no_seal`, `C4Spec.Proofs.SevenSigns.ownerForSeal_retain_10`, `C4Spec.Proofs.SevenSigns.ownerForSeal_retain_9`, `C4Spec.Proofs.SevenSigns.ownerForSeal_change_35`, `C4Spec.Proofs.SevenSigns.ownerForSeal_change_34`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/seven-signs.json`
- Rust implementation: pureCore: `crates/l2-server/src/game_server/seven_signs.rs::team_standings`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Events/SevenSigns/Rules.js`, `src/GameServer/Events/SevenSigns/Status.js`, `src/GameServer/Events/SevenSigns/Festival.js`; symbols `standings`, `advance`, `status`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `partial` - Native uses stone count as raw (adds p.count, no contribution field), festival is always 0, page 2 best scores are 0, page 3 percentages are 0 and page 4 hard-codes winner 0 before RESULTS (issue 333).
- Issue: [#333](https://github.com/TON14/L2Solo/issues/333)
- Cross domains: D1, D2
- Plan: Use the C4Spec standings model and vectors to replace count-based raw with contribution + festival; wire records/pots and projected status pages; add boundary/rounding tests.

##### `seven_signs.faction_join` - Seven Signs faction join gates and Dawn fee/certificate

- Rule mapping: registry rule `seven_signs.faction_join`
- Area: Seven Signs
- In scope: yes
- Formula: Join is allowed only during COMPETE when the player has no side, side in {1 Dusk, 2 Dawn}, seal in {1 Avarice, 2 Gnosis, 3 Strife}, and first class transfer rank >= 1. If castleRules and rank >= 2: a player whose clan owns a castle or whose clan alliance contains a castle owner must join Dawn; a non-castle player joining Dawn pays one certificate 6388 if held, otherwise Adena 57 x dawnFee, but only when the configured dawnFee > 0 (fee=0 means no payment). Side and seal are locked for the cycle; credit/contribution initialize to 0.
- Model: Clean-room C4Spec.SevenSigns component model: joinAllowed/joinSideAllowed/dawnFeeApplies predicates (dawnFeeApplies includes 0 < fee and rank/castle gates) with 15 audited theorems; fee/certificate inventory transactions and class-lineage rank are host/runtime vectors.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server Seven Signs state/status paths and pre-cutover Events/SevenSigns rules; row owner: cov-d67
- Public citations: `l2solo-js-seven-signs-rules`, `l2solo-js-seven-signs-dialog`, `l2solo-js-clan-alliance-rules`, `l2solo-data-seven-signs`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/SevenSigns.lean`; status `proven-component`; theorems `C4Spec.Proofs.SevenSigns.joinAllowed_valid`, `C4Spec.Proofs.SevenSigns.joinAllowed_wrong_period`, `C4Spec.Proofs.SevenSigns.joinAllowed_already_joined`, `C4Spec.Proofs.SevenSigns.joinAllowed_rank_zero`, `C4Spec.Proofs.SevenSigns.joinAllowed_castle_dusk`, `C4Spec.Proofs.SevenSigns.joinAllowed_bad_seal`, `C4Spec.Proofs.SevenSigns.joinSideAllowed_castle_dawn`, `C4Spec.Proofs.SevenSigns.joinSideAllowed_castle_dusk`, `C4Spec.Proofs.SevenSigns.joinSideAllowed_noncastle_dusk`, `C4Spec.Proofs.SevenSigns.joinSideAllowed_rank_one`, `C4Spec.Proofs.SevenSigns.joinSideAllowed_rules_off`, `C4Spec.Proofs.SevenSigns.dawnFeeApplies_noncastle_dawn`, `C4Spec.Proofs.SevenSigns.dawnFeeApplies_castle_dawn`, `C4Spec.Proofs.SevenSigns.dawnFeeApplies_rank_one`, `C4Spec.Proofs.SevenSigns.dawnFeeApplies_rules_off`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/seven-signs.json`
- Rust implementation: pureCore: `crates/l2-server/src/game_server/seven_signs.rs::seven_signs_bypass`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Events/SevenSigns/Rules.js`, `src/GameServer/Events/SevenSigns/Dialog.js`; symbols `join`, `dialog`, `castle`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `partial` - Native join checks only COMPETE and side==0; it lacks the class-rank gate, castle/ally Dawn restriction, Dawn fee/certificate debit and contribution initialization (issue 333); depends on class lineage (D1/D3) and castle/ally state. dawnFeeApplies now requires fee > 0 so a zero fee never debits a certificate/Adena.
- Issue: [#333](https://github.com/TON14/L2Solo/issues/333)
- Cross domains: D1, D2, D3
- Plan: Wire the join predicate after class-lineage and castle/ally models are available; implement the fee/certificate transaction atomically and add tests.

##### `seven_signs.contribution_exchange` - Seal-stone contribution, conversion and limits

- Rule mapping: registry rule `seven_signs.contribution_exchange`
- Area: Seven Signs
- In scope: yes
- Formula: Seal stones: 6360 blue value 3, 6361 green value 5, 6362 red value 10 AA points. Contribute during COMPETE only: count is a positive safe integer <= 2,147,483,647, reward = value * count, require contribution + reward <= maxContribution (default 1,000,000), then count += count, contribution += reward, credit += reward and take the stones. Convert during VALIDATE only when side == winner: take stones and give AA item 5575 x (value * count); no contribution limit on convert; amount() validates a positive whole <= i32 max.
- Model: Clean-room C4Spec model with 9 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server Seven Signs state/status paths and pre-cutover Events/SevenSigns rules; row owner: cov-d67
- Public citations: `l2solo-js-seven-signs-rules`, `l2solo-js-seven-signs-dialog`, `l2solo-data-seven-signs`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/SevenSigns.lean`; status `proven-component`; theorems `C4Spec.Proofs.SevenSigns.stoneValue_blue`, `C4Spec.Proofs.SevenSigns.stoneValue_green`, `C4Spec.Proofs.SevenSigns.stoneValue_red`, `C4Spec.Proofs.SevenSigns.stoneValue_unknown`, `C4Spec.Proofs.SevenSigns.contributionReward_red5`, `C4Spec.Proofs.SevenSigns.contributionReward_zero`, `C4Spec.Proofs.SevenSigns.contributionAllowed_iff`, `C4Spec.Proofs.SevenSigns.contributionAllowed_at_limit`, `C4Spec.Proofs.SevenSigns.contributionAllowed_over_limit`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/seven-signs.json`
- Rust implementation: pureCore: `crates/l2-server/src/game_server/seven_signs.rs::seven_signs_bypass`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Events/SevenSigns/Rules.js`, `src/GameServer/Events/SevenSigns/Dialog.js`; symbols `exchange`, `amount`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `open` - No contribute/convert handlers or state natively (no contribution field, no stone debit/credit, no AA grant); maxContribution/dawnFee are display-only (issue 333).
- Issue: [#333](https://github.com/TON14/L2Solo/issues/333)
- Cross domains: D1, D2
- Plan: Implement contribution/convert transactions with inventory and state using the C4Spec conservation model; add limit/overflow/wrong-period vectors and tests.

##### `seven_signs.claim_and_cash` - Seven Signs claim and Mammon cash exchange

- Rule mapping: registry rule `seven_signs.claim_and_cash`
- Area: Seven Signs
- In scope: yes
- Formula: Claim during VALIDATE when side == winner: award = credit + bonus (positive safe integer <= 2,147,483,647), give AA item 5575 x award, set credit = bonus = count = 0; only winners can claim. Cash at Black Marketeer of Mammon (NPC 8092) during RESULTS or VALIDATE: take AA 5575 x n, give Adena 57 x n (1:1), n positive whole <= i32 max; reject when market closed. Unclaimed credit carries into the next cycle.
- Model: Clean-room C4Spec model with 15 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server Seven Signs state/status paths and pre-cutover Events/SevenSigns rules; row owner: cov-d67
- Public citations: `l2solo-js-seven-signs-rules`, `l2solo-js-seven-signs-dialog`, `l2solo-js-seven-signs-mammon`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/SevenSigns.lean`; status `proven-component`; theorems `C4Spec.Proofs.SevenSigns.claimAllowed_winner`, `C4Spec.Proofs.SevenSigns.claimAllowed_loser`, `C4Spec.Proofs.SevenSigns.claimAllowed_wrong_period`, `C4Spec.Proofs.SevenSigns.claimAllowed_draw`, `C4Spec.Proofs.SevenSigns.claimAward_eq`, `C4Spec.Proofs.SevenSigns.claimAward_zero_bonus`, `C4Spec.Proofs.SevenSigns.marketOpen_results`, `C4Spec.Proofs.SevenSigns.marketOpen_validate`, `C4Spec.Proofs.SevenSigns.marketOpen_compete`, `C4Spec.Proofs.SevenSigns.marketOpen_prepare`, `C4Spec.Proofs.SevenSigns.cashAllowed_one`, `C4Spec.Proofs.SevenSigns.cashAllowed_zero`, `C4Spec.Proofs.SevenSigns.cashAllowed_max`, `C4Spec.Proofs.SevenSigns.cashAllowed_over_max`, `C4Spec.Proofs.SevenSigns.cashAllowed_closed`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/seven-signs.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/seven_signs.rs::send_record_status`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Events/SevenSigns/Rules.js`, `src/GameServer/Events/SevenSigns/Dialog.js`; symbols `exchange`, `cash`, `marketOpen`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `open` - No claim or cash handler natively; NPC 8092 is loaded/spawned but has no dialog/market implementation (issue 333).
- Issue: [#333](https://github.com/TON14/L2Solo/issues/333)
- Cross domains: D1, D2
- Plan: Implement claim/cash with inventory/AA/Adena transactions once contribution state lands; add winner/period/bounds tests.

##### `seven_signs.dungeon_access` - Seven Signs dungeon, chamber and NPC access gating

- Rule mapping: registry rule `seven_signs.dungeon_access`
- Area: Seven Signs
- In scope: yes
- Formula: accessible(player, seal) = false without a side; true outside VALIDATE; during VALIDATE: a draw permits registered players, otherwise side == winner and controls(seal) where controls = period == VALIDATE && winner != 0 && owners[seal] == winner. Applies to necropolis/catacomb zones (Avarice/Gnosis) and the Disciples chamber (Avarice control & winning side); exit portals remain available; restrictDungeons=false bypasses. NPC canUse: 8092 always, 8112 exit; 8111/8113 require winner + controls(Avarice); 8126 requires winner + controls(Gnosis); 8093/8094 handle bless/curse.
- Model: Clean-room C4Spec model with 10 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server Seven Signs state/status paths and pre-cutover Events/SevenSigns rules; row owner: cov-d67
- Public citations: `l2solo-js-seven-signs-rules`, `l2solo-js-seven-signs`, `l2solo-js-seven-signs-dialog`, `l2solo-data-seven-signs`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/SevenSigns.lean`; status `proven-component`; theorems `C4Spec.Proofs.SevenSigns.controls_iff`, `C4Spec.Proofs.SevenSigns.controls_true`, `C4Spec.Proofs.SevenSigns.controls_wrong_period`, `C4Spec.Proofs.SevenSigns.controls_draw`, `C4Spec.Proofs.SevenSigns.accessible_no_side`, `C4Spec.Proofs.SevenSigns.accessible_compete`, `C4Spec.Proofs.SevenSigns.accessible_draw`, `C4Spec.Proofs.SevenSigns.accessible_winner_controls`, `C4Spec.Proofs.SevenSigns.accessible_winner_no_control`, `C4Spec.Proofs.SevenSigns.accessible_loser`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/seven-signs.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/teleport.rs::seven_signs_dungeon_html`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Events/SevenSigns/Rules.js`, `src/GameServer/Events/SevenSigns/index.js`, `src/GameServer/Events/SevenSigns/Dialog.js`; symbols `accessible`, `controls`, `canUse`, `mayEnter`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `open` - restrictDungeons is parsed but unused natively; there is no dungeon access enforcement and the fixed dungeon teleport does not consult Seven Signs state (issue 333).
- Issue: [#333](https://github.com/TON14/L2Solo/issues/333)
- Cross domains: D4, D7
- Plan: Add accessible/controls pure predicate and vectors (done); wire to dungeon/zones and NPC canUse; coordinate D4/D7.

##### `seven_signs.festival_round` - Seven Signs festival brackets, window, admission, scoring and prizes

- Rule mapping: registry rule `seven_signs.festival_round`
- Area: Seven Signs
- In scope: yes
- Formula: Five brackets max levels [31,42,53,64,99], points [60,70,100,120,150], fees [2700,4500,9000,13500,18000]; guide NPCs Dawn 8127-8131 / Dusk 8137-8141. Registration: COMPETE window with unit = accelerated ? min(60s, floor(phase*60s/80)) : 60s; opening = start + pause; start = opening + floor((now-opening)/(38*unit))*38*unit + 20*unit; end = start + 18*unit; requires end <= state.next and start > now; no existing run for bracket/side; party leader, size [festivalMinPlayers,9] (default 5), all members online/alive/within 500, level <= bracket max, same side, no existing run; fee is paid in one stone colour as a single take entry [stone, fee / value] (one inventory take entry, not duplicated); on successful registration pots[bracket] += fee[bracket] and a run is reserved (failed registration leaves pot and runs unchanged). Admission at start filters eligible members (online/alive/level/side/within 650); if leader ineligible or eligible < minimum the run is deleted (fee stays in pot). Scoring: tagged festival NPC kills count if admitted, same start, now < end, member in roster, within 1300; offerings 1/2/5 (Primary/Secondary/Chest); each tag counted once; monsters spawn at elapsed 2/9/15 units. Finish: delete run; update best/records on score > 0 and end <= next. Prizes at COMPETE->RESULTS: for records whose side == winner, share = floor(pot/members), each member bonus += share, pot -= share*members (residual stays).
- Model: Clean-room C4Spec model with 10 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server Seven Signs state/status paths and pre-cutover Events/SevenSigns rules; row owner: cov-d67
- Public citations: `l2solo-js-seven-signs-festival`, `l2solo-js-seven-signs-dialog`, `l2solo-js-seven-signs-rules`, `l2solo-js-seven-signs-catalog`, `l2solo-data-seven-signs`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/SevenSigns.lean`; status `proven-component`; theorems `C4Spec.Proofs.SevenSigns.festivalPoints_eq`, `C4Spec.Proofs.SevenSigns.festivalFees_eq`, `C4Spec.Proofs.SevenSigns.bracketMaxLevels_eq`, `C4Spec.Proofs.SevenSigns.stoneCountForFee_2700_blue`, `C4Spec.Proofs.SevenSigns.stoneCountForFee_2700_green`, `C4Spec.Proofs.SevenSigns.stoneCountForFee_2700_red`, `C4Spec.Proofs.SevenSigns.stoneCountForFee_zero_value`, `C4Spec.Proofs.SevenSigns.potShare_eq`, `C4Spec.Proofs.SevenSigns.potShare_zero_members`, `C4Spec.Proofs.SevenSigns.potShare_remainder`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/seven-signs.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/seven_signs.rs::status_packet`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Events/SevenSigns/Festival.js`, `src/GameServer/Events/SevenSigns/Dialog.js`, `data/World/c4_seven_signs.json`; symbols `windowFor`, `enter`, `admit`, `kill`, `finish`, `sync`
- Data audit: Seven Signs content snapshot: festival keys 8, monsters 60, locations 37 in data/World/c4_seven_signs.json; bracket points/fees/levels and pot split are pinned in oracle-vectors/seven-signs.json. Evidence: `verification/c4/oracle-vectors/seven-signs.json`
- Gap status: `open` - No festival runs, records, pots, monsters, timers or prizes natively; page 2 scores are always 0 and festivalMinPlayers is unused (issue 333); depends on D1 kill override, D4 timers/spawns, D7 monster/NPC content. Registration vectors now include bracket fee (potDelta 2700/9000) and a single take entry [[stone, fee/value]] (stone 6360 for bracket 0, 6361 for bracket 2), and rejected registrations leave pot and runs unchanged.
- Issue: [#333](https://github.com/TON14/L2Solo/issues/333)
- Cross domains: D1, D4, D7
- Plan: Keep window/admission/score/prize model and vectors; implement after core Seven Signs and D4/D7 content support; cross-link D1/D4/D7.

##### `seven_signs.certificates` - Seven Signs castle certificates for Dawn fee

- Rule mapping: registry rule `seven_signs.certificates`
- Area: Seven Signs
- In scope: yes
- Formula: Castle lord (chamberlain NPC, owner clan lord) can issue certificate item 6388: only during COMPETE, castleRules enabled, siege not active and issued_for_castle + 10 <= 300; action takes 10,000 Adena and gives 10 certificates (6388, stackable). Certificates can substitute for the Dawn fee at join.
- Model: Clean-room C4Spec model with 6 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server Seven Signs state/status paths and pre-cutover Events/SevenSigns rules; row owner: cov-d67
- Public citations: `l2solo-js-seven-signs-rules`, `l2solo-js-seven-signs-dialog`, `l2solo-js-seven-signs-catalog`, `l2solo-data-seven-signs`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/SevenSigns.lean`; status `proven-component`; theorems `C4Spec.Proofs.SevenSigns.certificateAllowed_290`, `C4Spec.Proofs.SevenSigns.certificateAllowed_291`, `C4Spec.Proofs.SevenSigns.certificateAllowed_310`, `C4Spec.Proofs.SevenSigns.certificateAllowed_wrong_period`, `C4Spec.Proofs.SevenSigns.certificateAllowed_siege_active`, `C4Spec.Proofs.SevenSigns.certificateAllowed_rules_off`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/seven-signs.json`
- Rust implementation: none
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Events/SevenSigns/Rules.js`, `src/GameServer/Events/SevenSigns/Dialog.js`, `src/GameServer/Events/SevenSigns/Catalog.js`; symbols `canIssueCertificates`, `certificates`, `items`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `open` - No chamberlain/services/certificate route natively; item 6388 is not present in the item catalog and no per-castle certificate map exists (issues 333/334).
- Issue: [#333](https://github.com/TON14/L2Solo/issues/333)
- Cross domains: D2
- Plan: Implement with castle services/ownership; add certificate item data and per-castle 300 cap tests; cross-link C8/D3.

##### `seven_signs.mammon_market_forge` - Mammon store, merchant, travel, unseal and smith-upgrade services

- Rule mapping: registry rule `seven_signs.mammon_market_forge`
- Area: Seven Signs
- In scope: yes
- Formula: NPC usability: 8092 Black Marketeer always (cash/AA + Weapon SA exchange links); 8112 chamber exit; 8111/8113 require winner side + controls(Avarice); 8126 Blacksmith requires winner side + controls(Gnosis) (traveling Giran/dungeons every mammonMinutes default 30; permanent in Giran when disabled); 8093/8094 bless/curse. Store 28 AA entries (max 1000 per purchase), merchant 73 trades, travel 14 destinations (AA price), unseal 68 rows (keep enchant) and upgrade 3,033 rows (require enchant 0; weapon exchanges +0); smith rows are [to, from, ..., price] in the pre-cutover Dialog: unseal row [6373,6674,1,5575,1072500] transforms held 6674 -> 6373, upgrade row [86,156,1,5575,282000] transforms held 156 -> 86; requires held.selfId == from, item unequipped and not pet-locked, and currentLoad + target.mass - held.mass <= maxLoad (defaults 0/0/0 and maxLoad unlimited when absent); transform from->to with AA price 5575.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server Seven Signs state/status paths and pre-cutover Events/SevenSigns rules; row owner: cov-d67
- Public citations: `l2solo-js-seven-signs-mammon`, `l2solo-js-seven-signs-dialog`, `l2solo-js-seven-signs-catalog`, `l2solo-data-seven-signs`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/seven-signs.json`
- Rust implementation: runtime: `crates/l2-server/src/data_loader.rs::load_seven_signs_npcs`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Events/SevenSigns/Mammon.js`, `src/GameServer/Events/SevenSigns/Dialog.js`, `src/GameServer/Events/SevenSigns/Catalog.js`, `data/World/c4_seven_signs.json`; symbols `Mammon`, `dialog`, `canUse`, `populate`
- Data audit: Seven Signs table census in oracle-vectors/seven-signs.json: store 28, merchant 73, unseal 68, upgrade 3,033, travel 14, mercenaries 20, locations 37, monsters 60, festival keys 8; store AA bounds max 1000, item 5575 prices, smith row direction [to, from] (6674->6373, 156->86) and load/enchant/pet-lock checks are pinned. Evidence: `verification/c4/oracle-vectors/seven-signs.json`
- Gap status: `open` - No store/merchant/travel/smith handlers natively; data files are loaded only for NPC spawns; mammonMinutes/dawnFee/maxContribution are parsed but unused except display; smith/forge data exists but is unread (issue 333). Forge vectors now follow the pre-cutover [to, from] destructuring (unseal 6674->6373, upgrade 156->86) and default load arithmetic to 0/unbounded instead of NaN.
- Issue: [#333](https://github.com/TON14/L2Solo/issues/333)
- Cross domains: D2, D3, D4
- Plan: Data-audit store/merchant/unseal/upgrade tables, keep the pure market/forge rules + vectors, and implement after core Seven Signs; coordinate D2 items/AA and D3/D4.

##### `seven_signs.record_item` - Record of Seven Signs purchase and use

- Rule mapping: registry rule `seven_signs.record_item`
- Area: Seven Signs
- In scope: yes
- Formula: Priest sells Record of Seven Signs (item 5707) for 500 Adena; purchase requires held Adena >= 500 and a free inventory slot, and on success debits 500 Adena, grants 1x 5707 and broadcasts; on insufficient Adena or no slot the request is rejected and state (Adena and items) is unchanged. Using 5707 shows SSQ status page 1 and does not consume the item (no state change). Native item use handles 5707 -> page 1, but the seven-signs record bypass returns static HTML and never debits 500 Adena or grants the item; item 5707 has no shop/drop source.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server Seven Signs state/status paths and pre-cutover Events/SevenSigns rules; row owner: cov-d67
- Public citations: `l2solo-js-seven-signs-dialog`, `l2solo-js-seven-signs-rules`, `l2solo-data-items-tree`, `l2solo-js-backpack`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/seven-signs.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/seven_signs.rs::seven_signs_bypass`, `crates/l2-server/src/game_server/items.rs::on_use_item`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Events/SevenSigns/Dialog.js`, `src/GameServer/Actor/Backpack.js`; symbols `dialog`, `useItem`
- Data audit: Item catalog audit in oracle-vectors/seven-signs.json: item 5707 is absent from data/Items at the audited snapshot; item-use handling for 5707 exists in native items.rs. Evidence: `verification/c4/oracle-vectors/seven-signs.json`
- Gap status: `partial` - Acquisition is missing; item-use exists but the record feature is unreachable without admin/DB seeding (issue 333). Rejected buy vectors now expect unchanged Adena/items; only successful buy changes state.
- Issue: [#333](https://github.com/TON14/L2Solo/issues/333)
- Cross domains: D2
- Plan: Implement purchase transaction with 500 Adena + inventory/weight checks and give item 5707 a source; add TCP test.

##### `seven_signs.strife_effects` - Strife seal ownership effects: tax limits, door damage and mercenary templates

- Rule mapping: registry rule `seven_signs.strife_effects`
- Area: Seven Signs
- In scope: yes
- Formula: Strife ownership (owners[STRIFE] when controls in VALIDATE = winner side owns Strife): castle tax limits [no owner 15, Dusk 5, Dawn 25] percent with CastleServices.setTax clamping and D2 shop tax applying min(tax, taxLimit) (C4Spec.Economy.taxLimitPct); siege door damage when strife active: damage = max(1, round(damage / (strife == 2 ? 1.1 : 0.8))) (Dawn stronger -> 91 for 100, Dusk weaker -> 125); castle guard/mercenary templates replaced by Dusk/Dawn rows from data/World/c4_seven_signs.json mercenaries (20 entries: Dawn 12722-12731, Dusk 12752-12761) with name/level/maxHp/maxMp/pAtk/pDef/mAtk/mDef/atkSpd/castSpd; chamber 8111/8112 is Avarice-controlled.
- Model: Clean-room C4Spec model with 3 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server Seven Signs state/status paths and pre-cutover Events/SevenSigns rules; row owner: cov-d67
- Public citations: `l2solo-js-seven-signs-rules`, `l2solo-js-castle-siege`, `l2solo-js-castle-services`, `l2solo-js-castle-finance`, `l2solo-data-seven-signs`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/SevenSigns.lean`; status `proven-component`; theorems `C4Spec.Proofs.SevenSigns.strifeTaxLimit_known`, `C4Spec.Proofs.SevenSigns.strifeTaxLimit_matches_economy_known`, `C4Spec.Proofs.SevenSigns.taxLimitPct_known_from_seven_signs`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/seven-signs.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/seven_signs.rs::strife`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Events/SevenSigns/Rules.js`, `src/GameServer/Siege/CastleSiege.js`, `src/GameServer/Siege/CastleServices.js`, `src/GameServer/Siege/CastleFinance.js`; symbols `controls`, `strife`, `taxLimit`, `hitStructure`, `setTax`
- Data audit: Seven Signs mercenary data: 20 rows in data/World/c4_seven_signs.json (Dawn 12722-12731, Dusk 12752-12761) with full combat fields; pinned in oracle-vectors/seven-signs.json; D2 shop-tax vectors already pin the 15/5/25 tax ceilings. Evidence: `verification/c4/oracle-vectors/seven-signs.json`
- Gap status: `open` - No native tax/door-damage/mercenary replacement path; observer reports taxRate/treasury 0 (issues 333/334); D2 owns tax/treasury application and D3 owns door damage.
- Issue: [#333](https://github.com/TON14/L2Solo/issues/333)
- Cross domains: D2, D3, D4
- Plan: Wire Strife state -> tax limit (D2), door damage (D3/C5) and mercenary template mapping (C7); add runtime tests.

##### `seven_signs.priest_blessing` - Seven Signs priest blessing/curse proximity effects

- Rule mapping: registry rule `seven_signs.priest_blessing`
- Area: Seven Signs
- In scope: yes
- Formula: During VALIDATE when controls(GNOSIS) (winner owns Gnosis): registered players within 500 of Orator of Revelations (8094, winner) receive a 20-minute (1,200,000 ms) non-dispellable buff; those within 500 of Preacher of Doom (8093, loser) receive a debuff; at most one effect per player (skip if already present). Winner mage 4365 / winner fighter 4364; loser mage 4362 / loser fighter 4361. Winner: root/stun/paralyze vuln 0.75; mage also derangement vuln 0.75 and cancelResist 25; fighter also maxLoadMul 1.25 and poison/bleed vuln 0.75. Loser: sleep/root/stun vuln 1.5; mage also castSpdMul 0.7; fighter also pAccuracyCombatAdd -10. Effect key seven_signs, level 2.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server Seven Signs state/status paths and pre-cutover Events/SevenSigns rules; row owner: cov-d67
- Public citations: `l2solo-js-seven-signs-world`, `l2solo-js-seven-signs-dialog`, `l2hub-c4-skill-4361`, `l2hub-c4-skill-4362`, `l2hub-c4-skill-4364`, `l2hub-c4-skill-4365`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/seven-signs.json`
- Rust implementation: none
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Events/SevenSigns/World.js`, `src/GameServer/Events/SevenSigns/Dialog.js`; symbols `applySigns`, `dialog`
- Data audit: Public l2hub C4 skill pages 4361-4365 resolve; current data/Skills/Active/active.json does not contain the 4361-4365 effect templates (oracle-vectors/seven-signs.json); stats come from the pre-cutover SevenSigns/World.js table. Evidence: `verification/c4/oracle-vectors/seven-signs.json`
- Gap status: `open` - No 8093/8094 logic or Sign effect application natively; effect data for 4361-4365 is absent from current data/Skills (issue 333); D3 owns effect stat application.
- Issue: [#333](https://github.com/TON14/L2Solo/issues/333)
- Cross domains: D3, D4
- Plan: Data-audit the 4361-4365 effect templates; keep the pure trigger/stat table + vectors; implement with D3 effects after core Seven Signs; cross-link D3/D4.

##### `olympiad.competition` - Grand Olympiad competition (authority blocked)

- Rule mapping: registry rule `olympiad.competition`
- Area: Olympiad, heroes and noblesse
- In scope: yes
- Formula: C4 Grand Olympiad is a Noblesse-only PvP competition with a monthly/period cycle ranking participants and selecting Heroes. Exact eligibility gates (level/class/Noblesse), matchmaking, point/scoring, cycle period and reward schedule are not present in pre-cutover JS or current data/Rust and could not be pinned from public sources in the D6 discovery pass; no numeric formulas are invented.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server character status paths and NPC data (authority unresolved); row owner: cov-d67
- Public citations: `l2solo-data-npcs-tree`, `l2solo-data-items-tree`, `l2solo-js-datacache`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/olympiad-noblesse.json`
- Rust implementation: none
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `data/Npcs/c4_goddard_rune.json`; symbols `npcs`
- Data audit: Audit in oracle-vectors/olympiad-noblesse.json: NPC templates 8688 (Grand Olympiad Manager) and 8690 (Monument of Heroes) exist, but no olympiad handlers/state tables and no hero items 6611-6621 are present (issue 350). Evidence: `verification/c4/oracle-vectors/olympiad-noblesse.json`
- Gap status: `open` - Unimplemented subsystem; spawns exist; player guide is silent. Exact C4/Lisvus/Mobius rules remain authority-blocked (R-D6-8).
- Issue: [#350](https://github.com/TON14/L2Solo/issues/350)
- Cross domains: D5, D7
- Plan: Pin C4/Lisvus/Mobius Olympiad rules and data; decide M5 scope; model eligibility/period/points with vectors; coordinate D7 (third-class), D5 (PvP), D3 (skills).

##### `olympiad.hero_selection_and_status` - Hero selection and status (authority blocked)

- Rule mapping: registry rule `olympiad.hero_selection_and_status`
- Area: Olympiad, heroes and noblesse
- In scope: yes
- Formula: Heroes are selected from Olympiad standings per class/overall per C4 rules; Hero status grants hero-only skills/items (hero weapons have a separate ruleset; hero jewelry ids 6611-6621 are excluded from PK drops) and affects the UserInfo hero flag until the next selection. Exact hero count/duration/skill list/stat effects need pinned C4/Lisvus/Mobius sources; no pre-cutover JS implementation exists; hero items 6611-6621 are absent and is_hero is hard-coded false natively.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server character status paths and NPC data (authority unresolved); row owner: cov-d67
- Public citations: `l2solo-data-items-tree`, `l2solo-data-npcs-tree`, `l2solo-js-pk-drop-policy`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/olympiad-noblesse.json`
- Rust implementation: none
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `data/Items/Others`; symbols `items`
- Data audit: Audit in oracle-vectors/olympiad-noblesse.json: hero jewelry ids 6611-6621 are absent from the item catalog; native UserInfo/CharInfo hero byte is always 0 and death PK-drop candidates hard-code is_hero false (issue 350). Evidence: `verification/c4/oracle-vectors/olympiad-noblesse.json`
- Gap status: `open` - Unimplemented; hero items/skills absent from data; observer/UI has no hero status; authority unresolved (R-D6-8).
- Issue: [#350](https://github.com/TON14/L2Solo/issues/350)
- Cross domains: D2, D3, D5
- Plan: Pin authority; audit hero items/skills data; decide scope; model hero eligibility/status with E1; coordinate D1/D2 item protection, D3 skills, D5.

##### `noblesse.grant_and_status` - Noblesse grant and status (authority blocked)

- Rule mapping: registry rule `noblesse.grant_and_status`
- Area: Olympiad, heroes and noblesse
- In scope: yes
- Formula: In C4 Noblesse status is obtained through third-class transfer (level 76 / third profession); Noblesse is a prerequisite for Grand Olympiad participation and a character status that should be persisted and exposed in packets/UI. Exact effects (title, teleport rights, stat/skill entitlements) need pinned authority. Pre-cutover JS has no Noblesse module; native has no noblesse field/status and the third-profession quest runtime is not registered.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server character status paths and NPC data (authority unresolved); row owner: cov-d67
- Public citations: `l2solo-data-npcs-tree`, `l2solo-rust-quest-second-prof`, `l2solo-js-third-prof-trial`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/olympiad-noblesse.json`
- Rust implementation: none
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Quest/ThirdProfessionTrial.js`; symbols `id`, `minLevel`, `forClass`
- Data audit: Audit in oracle-vectors/olympiad-noblesse.json: 31 third-profession routes exist in l2-quest-core; no noblesse column/state or noblesse-named items/skills exists; Q1001 third-profession quest is unregistered (issue 350). Evidence: `verification/c4/oracle-vectors/olympiad-noblesse.json`
- Gap status: `open` - Unimplemented; depends on third-class transfer/quests (issues 292/327) and a character status model; authority unresolved (R-D6-8).
- Issue: [#350](https://github.com/TON14/L2Solo/issues/350)
- Cross domains: D1, D7
- Plan: Pin authority and packet representation; audit data; model grant/eligibility invariants with E1/E2; coordinate D1/D7.

##### `manor.seed_catalog` - C4 manor seed catalog and per-castle seed rows

- Rule mapping: registry rule `manor.seed_catalog`
- Area: Manor, fishing and dimensional rift
- In scope: yes
- Formula: C4 manor seed catalog: 190 seeds across 7 castles (Gludio 32, Dion 24, Giran 32, Oren 36, Aden 30, Innadril 20, Goddard 16), disjoint seed ids; each row carries seed item id, crop id, mature/reward ids, seed limit and crop limit; the typed Rust table adds level and alternative flags; extra pre-cutover non-C4 seeds 5045 and 5679 are excluded.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-siege-core manor, l2-items-core enchant/extractable and l2-server item/diamond paths; row owner: cov-d67
- Public citations: `l2solo-data-castle-services`, `l2solo-js-manor-data`, `l2solo-js-castle-manor`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/manor-fishing-rift.json`
- Rust implementation: pureCore: `crates/l2-siege-core/src/manor.rs::seed_by_id`, `crates/l2-siege-core/src/manor_data.rs::MANOR_SEEDS`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `data/World/c4_castle_services.json`, `src/GameServer/Manor/ManorData.js`, `src/GameServer/Siege/CastleManor.js`; symbols `seeds`, `seedById`, `getSeeds`
- Data audit: Audit in oracle-vectors/manor-fishing-rift.json: 190 rows with per-castle counts 32/24/32/36/30/20/16, disjoint seed ids, 5045/5679 absent, all seed/crop/mature/reward items resolve in the item catalog; typed manor data has 190 entries with levels/alternative flags (issue 211). Evidence: `verification/c4/oracle-vectors/manor-fishing-rift.json`
- Gap status: `partial` - Data audit is good and matches C4 per issue 211; manor data is not loaded at runtime and there is no manor NPC/trade/harvest path (issue 348).
- Issue: [#348](https://github.com/TON14/L2Solo/issues/348)
- Cross domains: D2
- Plan: Load manor data into runtime with the manor order/trade slice; audit remaining per-castle reward columns/limits; cross-link D2 crop items.

##### `manor.sow_chance` - Canonical C4 manor sow success chance

- Rule mapping: registry rule `manor.sow_chance`
- Area: Manor, fishing and dimensional rift
- In scope: yes
- Formula: Unknown seed -> 0; base = alternative ? 20 : 90; subtract 5 per target level outside seed.level +/- 5; then diff = |playerLevel - targetLevel| and if diff > 5 subtract 5*(diff-5); return max(1,chance). Canonical formula is the Rust/C4 per-level penalty (issue 211); pre-cutover JS ManorData.sowSuccessChance subtracts a flat 5 once and is stale (R-D6-1).
- Model: Clean-room C4Spec model with 14 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-siege-core manor, l2-items-core enchant/extractable and l2-server item/diamond paths; row owner: cov-d67
- Public citations: `l2solo-js-manor-data`, `l2solo-js-castle-manor`, `l2solo-data-castle-services`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Manor.lean`; status `proven-component`; theorems `C4Spec.Proofs.Manor.sowChance_seed5016_target10`, `C4Spec.Proofs.Manor.sowChance_seed5016_player0_target0`, `C4Spec.Proofs.Manor.sowChance_seed5016_player10_target20`, `C4Spec.Proofs.Manor.sowChance_seed5016_player0_target4`, `C4Spec.Proofs.Manor.sowChance_seed5016_player4_target4`, `C4Spec.Proofs.Manor.sowChance_alternative_base`, `C4Spec.Proofs.Manor.sowChance_clamped_to_one`, `C4Spec.Proofs.Manor.sowChance_ge_one`, `C4Spec.Proofs.Manor.bandPenalty_at_band`, `C4Spec.Proofs.Manor.bandPenalty_below_band`, `C4Spec.Proofs.Manor.bandPenalty_above_band`, `C4Spec.Proofs.Manor.levelDiffPenalty_within`, `C4Spec.Proofs.Manor.levelDiffPenalty_at_six`, `C4Spec.Proofs.Manor.levelDiffPenalty_ten`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/manor-fishing-rift.json`
- Rust implementation: pureCore: `crates/l2-siege-core/src/manor.rs::sow_success_chance`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Manor/ManorData.js`, `src/GameServer/Siege/CastleManor.js`; symbols `sowSuccessChance`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `partial` - No runtime caller; pre-cutover JS is stale relative to C4/Rust (recorded as R-D6-1; seed 5016 target 0/player 0 gives Rust 65 vs JS 85); manor runtime absent (issue 348).
- Issue: [#348](https://github.com/TON14/L2Solo/issues/348)
- Cross domains: D2
- Plan: Keep the canonical Rust/C4 formula and vectors (stale JS annotated); pin Lisvus/Mobius; wire with manor slice.

##### `manor.harvest_chance_and_yield` - Manor harvest success chance, Strong Type yield and crop amount

- Rule mapping: registry rule `manor.harvest_chance_and_yield`
- Area: Manor, fishing and dimensional rift
- In scope: yes
- Formula: Harvest success chance = max(1, 100 - (diff > 5 ? (diff-5)*5 : 0)) where diff = |playerLevel - targetLevel|. Harvest yield for seed id, target level and NPC skill ids: count = strong_multiplier(skill_ids), where each Strong Type skill 4303..=4311 multiplies by (skillId-4301) (4303 x2, 4311 x10; 4312 not Strong Type); then diff = targetLevel - (seed.level - 5) and if diff > 0 count += diff; harvest item = seed.crop_id, amount = count; unknown seed -> none.
- Model: Clean-room C4Spec model with 23 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-siege-core manor, l2-items-core enchant/extractable and l2-server item/diamond paths; row owner: cov-d67
- Public citations: `l2solo-js-manor-data`, `l2solo-js-castle-manor`, `l2solo-data-castle-services`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Manor.lean`; status `proven-component`; theorems `C4Spec.Proofs.Manor.harvestChance_diff5`, `C4Spec.Proofs.Manor.harvestChance_diff6`, `C4Spec.Proofs.Manor.harvestChance_diff10`, `C4Spec.Proofs.Manor.harvestChance_clamp`, `C4Spec.Proofs.Manor.harvestChance_ge_one`, `C4Spec.Proofs.Manor.strongMultiplier_empty`, `C4Spec.Proofs.Manor.strongMultiplier_4303`, `C4Spec.Proofs.Manor.strongMultiplier_4304`, `C4Spec.Proofs.Manor.strongMultiplier_4305`, `C4Spec.Proofs.Manor.strongMultiplier_4311`, `C4Spec.Proofs.Manor.strongMultiplier_4312`, `C4Spec.Proofs.Manor.strongMultiplier_4302`, `C4Spec.Proofs.Manor.strongMultiplier_combined`, `C4Spec.Proofs.Manor.strongMultiplier_order_independent`, `C4Spec.Proofs.Manor.strongMultiplier_high_combo`, `C4Spec.Proofs.Manor.strongMultiplier_ge_one`, `C4Spec.Proofs.Manor.harvestCount_5650_level10_target10`, `C4Spec.Proofs.Manor.harvestCount_base_level10_target10`, `C4Spec.Proofs.Manor.harvestCount_bonus_above`, `C4Spec.Proofs.Manor.harvestCount_no_bonus_at_band`, `C4Spec.Proofs.Manor.harvestCount_no_bonus_low`, `C4Spec.Proofs.Manor.harvestCount_bonus_partial`, `C4Spec.Proofs.Manor.harvestCount_mono_mult`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/manor-fishing-rift.json`
- Rust implementation: pureCore: `crates/l2-siege-core/src/manor.rs::harvest_success_chance`, `crates/l2-siege-core/src/manor.rs::strong_multiplier`, `crates/l2-siege-core/src/manor.rs::harvest_items`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Manor/ManorData.js`, `src/GameServer/Siege/CastleManor.js`; symbols `harvestSuccessChance`, `harvestItems`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `partial` - JS and Rust formulas agree; the pure kernel has no runtime caller and manor runtime is absent (issue 348).
- Issue: [#348](https://github.com/TON14/L2Solo/issues/348)
- Cross domains: D2
- Plan: Keep vectors/cross-check against ManorData.js harvestSuccessChance; wire runtime with F4; coordinate D2 crop items.

##### `manor.order_and_trade` - Manor order configuration, turnover, buy/sell and harvest claim

- Rule mapping: registry rule `manor.order_and_trade`
- Area: Manor, fishing and dimensional rift
- In scope: yes
- Formula: Castle owner configures manor orders for the next turnover: rows belong to that castle; action seed (buy seeds from players) or crop (crop procurement); quantity bounded by row seed limit (row[5]) or crop limit (row[6]); price 1..1,000,000; quantity requires positive price; crop requires rewardType 1 or 2; pending row starts at turnover(now) + DAY where turnover(now) = floor((now - 20:06)/DAY)*DAY + 20:06; on tick rows with starts <= now become active if quantity > 0 or are deleted; remaining = 0 before start, left if same turnover period else quantity. Buy: amount positive <= 50,000, <= remaining, cost bounded <= MAX_ADENA; take Adena and give seed item, credit treasury; decrement order left/set period. Sell: amount <= remaining, cost bounded, rewardType 2 uses secondary else primary, rewardCount = floor(cost / max(1, item(reward).price)); take crop, give reward, update harvest and treasury. Claim harvest: owner claims accumulated harvest items. Permissions: correct castle manor NPC, alive/not busy, within 250, owner clan; inventory capacity/weight; bounded amounts.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-siege-core manor, l2-items-core enchant/extractable and l2-server item/diamond paths; row owner: cov-d67
- Public citations: `l2solo-js-castle-manor`, `l2solo-js-castle-manor-bypass`, `l2solo-js-castle-services`, `l2solo-data-castle-services`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/manor-fishing-rift.json`
- Rust implementation: none
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Siege/CastleManor.js`, `src/GameServer/World/Generics/NpcBypasses/CastleManor.js`, `src/GameServer/Siege/CastleServices.js`; symbols `turnover`, `configure`, `tick`, `remaining`, `ownerMenu`, `claim`, `handle`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `open` - Manor runtime and data loading are absent natively (issue 348); the JS crop-sell treasury(data, -cost) direction needs C4 confirmation before wiring.
- Issue: [#348](https://github.com/TON14/L2Solo/issues/348)
- Cross domains: D2
- Plan: Data-audit and pin the treasury direction; keep the pure order/trade conservation model + vectors; implement with F1-F3 when the manor slice is scoped; cross-link D2/C8.

##### `fishing.rod_and_shot` - Fishing rod grades, enchant immunity and shot charge state

- Rule mapping: registry rule `fishing.rod_and_shot`
- Area: Manor, fishing and dimensional rift
- In scope: yes
- Formula: Fishing rod ids/grades: 6529 none, 6530 D, 6531 C, 6532 B, 6533 A, 6534 S, 7560 none; a fishing rod cannot be enchanted (6529..=6534 and 7560 rejected, plus 7816..=7831 as C4 restricted items); fishing shots are skills 2181-2186; using a shot requires an equipped rod, no charged shot, and matching rod/shot grade; success consumes the shot, charges the rod, marks skill reuse and broadcasts SkillStarted; no rod or grade mismatch is a no-op retaining the item.
- Model: Clean-room C4Spec model with 10 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-siege-core manor, l2-items-core enchant/extractable and l2-server item/diamond paths; row owner: cov-d67
- Public citations: `l2solo-js-backpack`, `l2solo-js-active-skills-data`, `l2solo-data-items-tree`, `l2solo-rust-c4-rules-core`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Manor.lean`; status `proven-component`; theorems `C4Spec.Proofs.Manor.rodEnchantImmune_6529`, `C4Spec.Proofs.Manor.rodEnchantImmune_6534`, `C4Spec.Proofs.Manor.rodEnchantImmune_7560`, `C4Spec.Proofs.Manor.rodEnchantImmune_7816`, `C4Spec.Proofs.Manor.rodEnchantImmune_7831`, `C4Spec.Proofs.Manor.rodEnchantImmune_6528`, `C4Spec.Proofs.Manor.rodEnchantImmune_6535`, `C4Spec.Proofs.Manor.rodEnchantImmune_7815`, `C4Spec.Proofs.Manor.rodEnchantImmune_7832`, `C4Spec.Proofs.Manor.rodEnchantImmune_1`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/manor-fishing-rift.json`
- Rust implementation: pureCore: `crates/l2-items-core/src/enchant_rules.rs::is_fishing_rod`, `crates/l2-items-core/src/enchant_rules.rs::valid_enchant_target`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Actor/Backpack.js`, `data/Skills/Active/active.json`; symbols `FISHING_ROD_GRADES`, `useFishShotItem`, `isFishingRod`, `fetchFishingRodGrade`
- Data audit: Item catalog audit: rod ids 6529-6534/7560 and restricted 7816-7831 are absent from data/Items; active skills 2181-2186 resolve (6 rows); pinned in oracle-vectors/manor-fishing-rift.json. Evidence: `verification/c4/oracle-vectors/manor-fishing-rift.json`
- Gap status: `open` - No native fishing cast/item-use path; rod item templates are missing; only the enchant-immunity rule is wired via items-core (issue 348).
- Issue: [#348](https://github.com/TON14/L2Solo/issues/348)
- Cross domains: D2, D3
- Plan: Audit rod/shot/zone data; keep pure rod/shot state + vectors; implement item-use/charge if fishing is scoped; keep fishing activity open (issue 348).

##### `fishing.extractable_catch` - Extractable container CSV parsing and product rolling

- Rule mapping: registry rule `fishing.extractable_catch`
- Area: Manor, fishing and dimensional rift
- In scope: yes
- Formula: The extractable CSV has 246 data rows; each entry has 1..N product groups, each a single product (item, count, chance%) or bracket product list with a chance; the parser rejects rows whose summed chance > 100. roll_products(products, rng) computes roll = floor(rng * 100) and walks groups with an inclusive cumulative chance range (roll >= chance_from && roll <= chance_from + chance; first matching group wins, boundaries are inclusive at both ends); a single product is returned if item/amount are positive, bracket groups return all positive items, and no matching group (or an invalid/zero single) yields an empty list — there is no fallback group. Pre-cutover JS resolves/rolls through the native parser and Backpack.useExtractableItem consumes the container and grants products with capacity/weight checks.
- Model: No Lean model: CSV parse census, roll = floor(rng*100), inclusive range boundaries, no-match empty output and error rows are pinned by oracle-vectors/manor-fishing-rift.json and the read-only parser/roller tests.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-siege-core manor, l2-items-core enchant/extractable and l2-server item/diamond paths; row owner: cov-d67
- Public citations: `l2solo-data-extractable-items`, `l2solo-js-c4-extractable`, `l2solo-js-backpack`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/manor-fishing-rift.json`
- Rust implementation: pureCore: `crates/l2-items-core/src/extractable_items.rs::parse_extractable_csv`, `crates/l2-items-core/src/extractable_items.rs::roll_products`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `data/ExtractableItems/extractable_items.csv`, `src/GameServer/Items/C4ExtractableItems.js`, `src/GameServer/Actor/Backpack.js`; symbols `loadExtractableItems`, `resolve`, `rollProducts`, `useExtractableItem`
- Data audit: CSV census in oracle-vectors/manor-fishing-rift.json: 246 rows; samples 6481/7631/7757 parsed; roll vectors pin rng -> floor(rng*100) inclusive group selection (0, 10, 11, 60, 61, 99.9) and no-match empty output; known issues in issue 220 (7631 10x Adena, 7630/5944/5967-5969, 45 fishing boxes). Evidence: `verification/c4/oracle-vectors/manor-fishing-rift.json`
- Gap status: `partial` - Parser/roller are tested but have no item-use caller; data is not loaded at runtime, so containers cannot be opened natively; historical data errors are tracked in issue 220 (issue 348). Roll vectors now use floor(rng*100), inclusive boundaries and empty no-match output (no fallback).
- Issue: [#220](https://github.com/TON14/L2Solo/issues/220)
- Cross domains: D2
- Plan: Wire extractable item use (consume container, roll products, capacity/weight, inventory broadcast); add vectors/TCP test; resolve issue 220 data errors; cross-link D2.

##### `fishing.activity` - Fishing activity (authority/data blocked)

- Rule mapping: registry rule `fishing.activity`
- Area: Manor, fishing and dimensional rift
- In scope: yes
- Formula: C4 fishing activity rules (fishing skill type/level requirements, water/zone requirements, casting/minigame/timing, bait/lure consumption, catch table, success/failure, rod charge/durability, shot use, extractions) are not present in pre-cutover JS (only rod/shot charging and extractable containers) or current data/Rust; no fishing cast, zone table or catch table was found.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-siege-core manor, l2-items-core enchant/extractable and l2-server item/diamond paths; row owner: cov-d67
- Public citations: `l2solo-data-npcs-tree`, `l2solo-js-backpack`, `l2solo-js-active-skills-data`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/manor-fishing-rift.json`
- Rust implementation: none
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Actor/Backpack.js`, `data/Html/help/7561.htm`; symbols `useFishShotItem`, `fetchFishingRodGrade`
- Data audit: Audit in oracle-vectors/manor-fishing-rift.json: rod templates absent, fishing skill type absent, no catch/zone table rows; only help page 7561 and NPCs 8578/8579 exist (issue 348). Evidence: `verification/c4/oracle-vectors/manor-fishing-rift.json`
- Gap status: `open` - Unimplemented subsystem; data missing; scope decision needed; pre-cutover JS only charges shots and rolls extractables (issue 348).
- Issue: [#348](https://github.com/TON14/L2Solo/issues/348)
- Cross domains: D3, D4
- Plan: Pin C4/Lisvus/Mobius fishing; data-audit skill/zones/catch/items; decide M5 scope; if deferred keep open-gap with honest status; cross-link F5/F6, D4, D3.

##### `rift.diamond_exchange` - Dimensional Diamond exchange conservation and inventory rules

- Rule mapping: registry rule `rift.diamond_exchange`
- Area: Manor, fishing and dimensional rift
- In scope: yes
- Formula: Dimensional Diamond item 7562 exchanges at 18 NPCs (7006, 7059, 7080, 7134, 7146, 7177, 7233, 7237, 7256, 7320, 7540, 7576, 7836, 7848, 7878, 7899, 8275, 8320) for 18 Scroll of Escape items 7117-7134 at cost 5 or 8 diamonds. Pre-cutover rules: NPC selfId in catalog, nearby talking NPC, actor not busy, recipe exists; consume cost diamonds from unequipped stacks in id order; if reward stack missing require a free inventory slot (freedSlots > 0 or items.length + 1 <= limit); stack overflow nextAmount <= 2^31-1; weight delta = scroll mass - consumed diamond mass, reject if delta > 0 and currentLoad + delta > maxLoad; DB transaction gives 1 scroll and broadcasts updates.
- Model: Clean-room C4Spec model with 5 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-siege-core manor, l2-items-core enchant/extractable and l2-server item/diamond paths; row owner: cov-d67
- Public citations: `l2solo-js-diamond-catalog`, `l2solo-js-diamond-exchange`, `l2solo-data-dimensional-diamonds`, `l2solo-data-items-tree`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Manor.lean`; status `proven-component`; theorems `C4Spec.Proofs.Manor.diamondExchange_conserves_case`, `C4Spec.Proofs.Manor.diamondExchange_under_consumed`, `C4Spec.Proofs.Manor.diamondExchange_over_consumed`, `C4Spec.Proofs.Manor.diamondExchange_bad_scroll`, `C4Spec.Proofs.Manor.diamondExchange_no_scroll`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/manor-fishing-rift.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/teleport.rs::gatekeeper_html`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Items/DimensionalDiamondCatalog.js`, `src/GameServer/World/Generics/NpcBypasses/DiamondExchange.js`, `data/Items/dimensional_diamond_exchanges.json`; symbols `hasNpc`, `hasRecipe`, `recipe`, `DiamondExchange`
- Data audit: Data audit in oracle-vectors/manor-fishing-rift.json: 18 NPCs and 18 recipes (11 cost 5, 7 cost 8), item 7562 and all 7117-7134 resolve; 18 NPCs match the rendered gatekeeper link list (issues 348/220). Evidence: `verification/c4/oracle-vectors/manor-fishing-rift.json`
- Gap status: `open` - The gatekeeper link is rendered but no bypass handler is registered, recipes are unread and no transaction/capacity/weight checks exist; data NPC list duplicates the hard-coded link list (issue 348).
- Issue: [#348](https://github.com/TON14/L2Solo/issues/348)
- Cross domains: D2, D7
- Plan: Wire data load + handler + inventory transaction and fix the dead link; pure conservation vectors exist; add TCP test; cross-link D2 and D7 Q635.

##### `rift.passage_access` - Dimensional Rift passage access and Q635 boundary

- Rule mapping: registry rule `rift.passage_access`
- Area: Manor, fishing and dimensional rift
- In scope: yes
- Formula: Dimensional Rift access is driven by quest Q635 In the Dimensional Rift (in the mid-quest batch 385/419/422/634/635 in l2-quest-core); passage events/teleports and Rift NPC interactions belong to D7 quest content. C4 Rift room/party rules require authority audit; native hot quest runtime registers only beginner/low-level quests, so Q635 is not active and there is no Rift instance/room state.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-siege-core manor, l2-items-core enchant/extractable and l2-server item/diamond paths; row owner: cov-d67
- Public citations: `l2solo-rust-quest-second-prof`, `l2solo-js-datacache`, `l2solo-js-quest-registry`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/manor-fishing-rift.json`
- Rust implementation: none
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Quest/QuestRegistry.js`; symbols `entries`, `midQuestEntry`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `open` - Unimplemented in hot runtime; Rift-specific rules are not separately modelled; D7 owns Q635 content and D4 owns zones/teleports (issue 327).
- Issue: [#327](https://github.com/TON14/L2Solo/issues/327)
- Cross domains: D4, D7
- Plan: Coordinate D7 for Q635; pin C4 Rift room/party rules; record open-gap and only model if Rift instance rules are in M5 scope; audit Rift zones/NPCs.

##### `D6.oos-bot-clan-simulation` - Out-of-scope: bot clan simulation, war director and clan-hall economy

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Out-of-scope: bot clan simulation and event scripts
- In scope: no - L2Solo bot simulation/autonomy policy (autonomous clan goals/equipment/raid planning, war director/grievance/ceasefire, dues/contribution, bot siege readiness/tactics, bot clan-hall finance and Seven Signs bot voting/travel) is not C4 semantics.
- Formula: Out of scope: L2Solo bot simulation/autonomy policy (autonomous clan goals/equipment/raid planning, war director/grievance/ceasefire, dues/contribution, bot siege readiness/tactics, bot clan-hall finance and Seven Signs bot voting/travel) is not C4 semantics.
- Model: No Lean model; out-of-scope boundary.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server platform/bot or content scripts; row owner: cov-d67
- Public citations: none - Out-of-scope boundary; no C4 rule evidence is claimed.
- Lean: status `not-applicable`
- Refinement: status `not-applicable`
- Oracle vectors: none - Out-of-scope boundary; no per-rule vectors.
- Rust implementation: Out-of-scope: see reason.
- JS reference: Out-of-scope: see reason.
- Data audit: Out-of-scope boundary.
- Gap status: `not-applicable`
- Issue: none
- Plan: Keep bot policy in its own crates/ownership; record cold-state divergences (C-D6-2/C-D6-3/C-D6-5/R-D6-9) in gap-report instead of modelling them as C4 rules.

##### `D6.oos-event-timers-scripts` - Out-of-scope: Seven Signs/festival/Mammon/manor/hall timers and scripted NPC flows

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Out-of-scope: bot clan simulation and event scripts
- In scope: no - Scheduling, timers, dialog scripts and presentation are handled by D8 event-loop/UI boundaries and platform code; rule-level state/formulas/eligibility stay in D6.
- Formula: Out of scope: Scheduling, timers, dialog scripts and presentation are handled by D8 event-loop/UI boundaries and platform code; rule-level state/formulas/eligibility stay in D6.
- Model: No Lean model; out-of-scope boundary.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server platform/bot or content scripts; row owner: cov-d67
- Public citations: none - Out-of-scope boundary; no C4 rule evidence is claimed.
- Lean: status `not-applicable`
- Refinement: status `not-applicable`
- Oracle vectors: none - Out-of-scope boundary; no per-rule vectors.
- Rust implementation: Out-of-scope: see reason.
- JS reference: Out-of-scope: see reason.
- Data audit: Out-of-scope boundary.
- Gap status: `not-applicable`
- Issue: none
- Plan: Keep rule-level D6 models; record scheduling/timezone decisions (R-D6-5/R-D6-7) in gap-report and registry knownDivergences.


### D7 - Quests / NPC / content rules

Goal scope: General quest runtime/state/reward; NPC skills/spawns; data/content audits; individual quests via data audit + representative invariants, not line-by-line Lean.

#### Area inventory

| Area | Rows |
| --- | --- |
| Quest runtime and state | `D7.quest-runtime-state`, `quest.registry_activation`, `quest.family_runtime_adapters`, `quest.talk_selection`, `quest.bypass_event_gating`, `quest.hook_dispatch`, `quest.client_journal_condition`, `quest.abort_cleanup`, `quest.first_profession_transfer`, `quest.quest_spawn_ownership` |
| Quest rewards and representative quest invariants | `D7.quest-rewards-representative`, `quest.declarative_requirements`, `quest.declarative_drop_rules`, `quest.declarative_deliver_gather`, `quest.declarative_exchange_convert`, `quest.declarative_cashout_bonus`, `quest.declarative_reward_choice`, `quest.authored_reward_data`, `quest.definition_integrity`, `quest.forest_watch_chain`, `quest.recipe_field_contract`, `quest.third_profession_routes` |
| NPC skills, spawns and templates | `D7.npc-skills-spawns-templates`, `npc.grand_boss_overlay`, `npc.template_precedence`, `npc.raid_entity_balance`, `npc.strong_type_max_hp_mul`, `npc.skill_binding_integrity`, `npc.skill_catalogue_composition`, `npc.ai_type_assignment`, `npc.quest_npc_availability`, `npc.spawn_catalogue_integrity`, `npc.quest_content_bindings`, `npc.dynamic_service_npcs` |
| Data/content audits | `D7.data-content-audits`, `content.cross_reference_integrity`, `content.hash_manifest`, `content.audit_coverage` |
| Out-of-scope: full per-quest scripts | `D7.oos-full-quest-scripts` |

#### Rows

| Row | Rule ID | Area | Classification | In scope | Lean | Refinement | Vectors | Gap | Owner | Issue |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `D7.quest-runtime-state` | - | Quest runtime and state | open-gap | yes | not-modeled | none | 1 | open | lead | [#327](https://github.com/TON14/L2Solo/issues/327) |
| `D7.quest-rewards-representative` | - | Quest rewards and representative quest invariants | open-gap | yes | not-modeled | none | 2 | partial | lead | [#335](https://github.com/TON14/L2Solo/issues/335) |
| `D7.npc-skills-spawns-templates` | - | NPC skills, spawns and templates | open-gap | yes | not-modeled | none | 3 | partial | lead | [#351](https://github.com/TON14/L2Solo/issues/351) |
| `D7.data-content-audits` | - | Data/content audits | open-gap | yes | not-modeled | none | 1 | partial | lead | [#288](https://github.com/TON14/L2Solo/issues/288) |
| `npc.grand_boss_overlay` | `npc.grand_boss_overlay` | NPC skills, spawns and templates | data-verified | yes | not-modeled | none | 1 | partial | m5-boss | [#328](https://github.com/TON14/L2Solo/issues/328) |
| `quest.registry_activation` | `quest.registry_activation` | Quest runtime and state | open-gap | yes | not-modeled | none | 1 | open | cov-d67 | [#327](https://github.com/TON14/L2Solo/issues/327) |
| `quest.family_runtime_adapters` | `quest.family_runtime_adapters` | Quest runtime and state | open-gap | yes | not-modeled | none | 1 | open | cov-d67 | [#327](https://github.com/TON14/L2Solo/issues/327) |
| `quest.talk_selection` | `quest.talk_selection` | Quest runtime and state | tested-only | yes | proven-component | none | 1 | partial | cov-d67 | [#327](https://github.com/TON14/L2Solo/issues/327) |
| `quest.bypass_event_gating` | `quest.bypass_event_gating` | Quest runtime and state | tested-only | yes | proven-component | none | 1 | partial | cov-d67 | [#327](https://github.com/TON14/L2Solo/issues/327) |
| `quest.hook_dispatch` | `quest.hook_dispatch` | Quest runtime and state | open-gap | yes | not-modeled | none | 1 | partial | cov-d67 | [#327](https://github.com/TON14/L2Solo/issues/327) |
| `quest.client_journal_condition` | `quest.client_journal_condition` | Quest runtime and state | tested-only | yes | proven-component | none | 1 | partial | cov-d67 | [#327](https://github.com/TON14/L2Solo/issues/327) |
| `quest.abort_cleanup` | `quest.abort_cleanup` | Quest runtime and state | tested-only | yes | proven-component | none | 1 | partial | cov-d67 | [#327](https://github.com/TON14/L2Solo/issues/327) |
| `quest.first_profession_transfer` | `quest.first_profession_transfer` | Quest runtime and state | open-gap | yes | not-modeled | none | 1 | open | cov-d67 | [#327](https://github.com/TON14/L2Solo/issues/327) |
| `quest.quest_spawn_ownership` | `quest.quest_spawn_ownership` | Quest runtime and state | open-gap | yes | proven-component | none | 1 | open | cov-d67 | [#327](https://github.com/TON14/L2Solo/issues/327) |
| `quest.declarative_requirements` | `quest.declarative_requirements` | Quest rewards and representative quest invariants | tested-only | yes | proven-component | none | 1 | closed | cov-d67 | - |
| `quest.declarative_drop_rules` | `quest.declarative_drop_rules` | Quest rewards and representative quest invariants | tested-only | yes | proven-component | none | 1 | closed | cov-d67 | - |
| `quest.declarative_deliver_gather` | `quest.declarative_deliver_gather` | Quest rewards and representative quest invariants | tested-only | yes | not-modeled | none | 1 | closed | cov-d67 | - |
| `quest.declarative_exchange_convert` | `quest.declarative_exchange_convert` | Quest rewards and representative quest invariants | tested-only | yes | not-modeled | none | 1 | closed | cov-d67 | - |
| `quest.declarative_cashout_bonus` | `quest.declarative_cashout_bonus` | Quest rewards and representative quest invariants | tested-only | yes | proven-component | none | 1 | closed | cov-d67 | - |
| `quest.declarative_reward_choice` | `quest.declarative_reward_choice` | Quest rewards and representative quest invariants | tested-only | yes | proven-component | none | 1 | closed | cov-d67 | - |
| `quest.authored_reward_data` | `quest.authored_reward_data` | Quest rewards and representative quest invariants | data-verified | yes | not-modeled | none | 1 | partial | cov-d67 | [#218](https://github.com/TON14/L2Solo/issues/218) |
| `quest.definition_integrity` | `quest.definition_integrity` | Quest rewards and representative quest invariants | tested-only | yes | not-modeled | none | 1 | closed | cov-d67 | - |
| `quest.forest_watch_chain` | `quest.forest_watch_chain` | Quest rewards and representative quest invariants | open-gap | yes | not-modeled | none | 1 | open | cov-d67 | [#327](https://github.com/TON14/L2Solo/issues/327) |
| `quest.recipe_field_contract` | `quest.recipe_field_contract` | Quest rewards and representative quest invariants | open-gap | yes | not-modeled | none | 1 | open | cov-d67 | [#327](https://github.com/TON14/L2Solo/issues/327) |
| `quest.third_profession_routes` | `quest.third_profession_routes` | Quest rewards and representative quest invariants | data-verified | yes | not-modeled | none | 1 | partial | cov-d67 | [#327](https://github.com/TON14/L2Solo/issues/327) |
| `npc.template_precedence` | `npc.template_precedence` | NPC skills, spawns and templates | data-verified | yes | not-modeled | none | 1 | partial | cov-d67 | [#351](https://github.com/TON14/L2Solo/issues/351) |
| `npc.raid_entity_balance` | `npc.raid_entity_balance` | NPC skills, spawns and templates | data-verified | yes | not-modeled | none | 1 | open | cov-d67 | [#335](https://github.com/TON14/L2Solo/issues/335) |
| `npc.strong_type_max_hp_mul` | `npc.strong_type_max_hp_mul` | NPC skills, spawns and templates | data-verified | yes | not-modeled | none | 1 | closed | cov-d67 | - |
| `npc.skill_binding_integrity` | `npc.skill_binding_integrity` | NPC skills, spawns and templates | data-verified | yes | not-modeled | none | 1 | partial | cov-d67 | [#351](https://github.com/TON14/L2Solo/issues/351) |
| `npc.skill_catalogue_composition` | `npc.skill_catalogue_composition` | NPC skills, spawns and templates | data-verified | yes | not-modeled | none | 1 | partial | cov-d67 | [#351](https://github.com/TON14/L2Solo/issues/351) |
| `npc.ai_type_assignment` | `npc.ai_type_assignment` | NPC skills, spawns and templates | data-verified | yes | not-modeled | none | 1 | open | cov-d67 | [#351](https://github.com/TON14/L2Solo/issues/351) |
| `npc.quest_npc_availability` | `npc.quest_npc_availability` | NPC skills, spawns and templates | data-verified | yes | not-modeled | none | 1 | partial | cov-d67 | [#327](https://github.com/TON14/L2Solo/issues/327) |
| `npc.spawn_catalogue_integrity` | `npc.spawn_catalogue_integrity` | NPC skills, spawns and templates | data-verified | yes | not-modeled | none | 1 | partial | cov-d67 | [#215](https://github.com/TON14/L2Solo/issues/215) |
| `npc.quest_content_bindings` | `npc.quest_content_bindings` | NPC skills, spawns and templates | data-verified | yes | not-modeled | none | 1 | partial | cov-d67 | [#318](https://github.com/TON14/L2Solo/issues/318) |
| `npc.dynamic_service_npcs` | `npc.dynamic_service_npcs` | NPC skills, spawns and templates | data-verified | yes | not-modeled | none | 1 | open | cov-d67 | [#351](https://github.com/TON14/L2Solo/issues/351) |
| `content.cross_reference_integrity` | `content.cross_reference_integrity` | Data/content audits | data-verified | yes | not-modeled | none | 1 | partial | cov-d67 | [#288](https://github.com/TON14/L2Solo/issues/288) |
| `content.hash_manifest` | `content.hash_manifest` | Data/content audits | data-verified | yes | not-modeled | none | 1 | closed | cov-d67 | - |
| `content.audit_coverage` | `content.audit_coverage` | Data/content audits | data-verified | yes | not-modeled | none | 1 | partial | cov-d67 | [#288](https://github.com/TON14/L2Solo/issues/288) |
| `D7.oos-full-quest-scripts` | - | Out-of-scope: full per-quest scripts | out-of-scope | no | not-applicable | not-applicable | - | not-applicable | cov-d67 | - |

#### Row details

##### `D7.quest-runtime-state` - Quest runtime and state

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Quest runtime and state
- In scope: yes
- Formula: Quest registry activation/adapters, talk/event gating, hook dispatch, journal filtering, abort cleanup, first-profession transfer and quest-spawn ownership.
- Model: C4Spec.QuestRuntime component model + vectors (oracle-vectors/quest-runtime-state.json).
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-quest-core / l2-server quests; row owner: lead
- Public citations: `l2solo-js-quest-registry`, `l2solo-js-quest-service`, `l2solo-js-quest-state`, `l2solo-js-npc-talk`, `l2solo-js-spawn-npcs`, `l2solo-rust-quest-declarative`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/quest-runtime-state.json`
- Rust implementation: Discovery target: crates/l2-quest-core and l2-server quests paths; issue 292 remaining onKill consumers.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Quest/QuestState.js, src/GameServer/Quest/QuestService.js, src/GameServer/Quest/QuestStep.js, src/GameServer/Quest/QuestRegistry.js, src/GameServer/World/Generics/NpcTalk.js
- Data audit: Registry audit: 180 defined / 16 disabled / 164 active / 41 registered / 123 unregistered.
- Gap status: `open`
- Issue: [#327](https://github.com/TON14/L2Solo/issues/327)
- Cross domains: D1, D5
- Plan: 123 active quests unreachable in native (issue 327); second-prof/clan runtime tracked in issue 292; hooks/quest spawns/radar and bypass gating gaps in D7-G6/G7/G8.

##### `D7.quest-rewards-representative` - Quest rewards and representative quest invariants

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Quest rewards and representative quest invariants
- In scope: yes
- Formula: Declarative quest semantics (requirements/drop/deliver/gather/exchange/cashout/reward choice/definition integrity), authored reward data and forest/recipe/third-profession invariants.
- Model: C4Spec.QuestRuntime component model + vectors (oracle-vectors/quest-declarative.json, quest-content.json) + data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server quest reward data and l2-cold-world-core (rewards); row owner: lead
- Public citations: `l2solo-js-declarative-quest`, `l2solo-js-quest-step`, `l2solo-js-quest-service`, `l2solo-rust-quest-declarative`, `l2solo-data-recipe-quests`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/quest-declarative.json`, `oracle-vectors/quest-content.json`
- Rust implementation: Discovery target: l2-server quest reward tables and l2-cold-world-core quest scaling.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Quest/QuestStep.js, src/GameServer/Quest/LowLevelDefinitions.js, src/GameServer/Quest/ForestWatchQuests.js, src/GameServer/Quest/BeginnerReward.js
- Data audit: Representative authored reward rows, forest/recipe/third-profession content audits in oracle-vectors/quest-content.json; recipe source refs 62/123 missing (issue 318).
- Gap status: `partial`
- Issue: [#335](https://github.com/TON14/L2Solo/issues/335)
- Cross domains: D1, D8
- Plan: Reference divergences Q003/Q215/Q216/Q402 recorded (issue 335); full authored reward audit and forest/recipe/third runtimes open (issues 327/318).

##### `D7.npc-skills-spawns-templates` - NPC skills, spawns and templates

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: NPC skills, spawns and templates
- In scope: yes
- Formula: NPC template precedence, Grand Boss overlay, RaidBossBalance, Strong Type maxHpMul data, skill bindings/catalogue, AI types, quest-NPC availability, spawn catalogue, quest content bindings and dynamic service NPCs.
- Model: Data audit model + oracle vectors (oracle-vectors/npc-content-audit.json, npc-template-content.json); Grand Boss overlay rule npc.grand_boss_overlay.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-world-data NPC loaders and l2-server NPC templates; row owner: lead
- Public citations: `l2solo-js-datacache`, `l2solo-js-npcs-data`, `l2solo-js-ai-data`, `l2solo-js-npc-skills`, `l2solo-data-npcs-tree`, `l2solo-data-grand-bosses`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/npc-content-audit.json`, `oracle-vectors/npc-template-content.json`, `oracle-vectors/npc-strong-type-hp.json`
- Rust implementation: Discovery target: l2-world-data NPC templates/skills/spawns and l2-server NpcTemplate loading.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Model/Npc.js, src/GameServer/Npc/Npc.js, src/GameServer/Npc/NpcSkills.js, src/GameServer/World/Generics/SpawnNpcs.js, src/GameServer/World/DayNightSpawnManager.js
- Data audit: Template/spawn/skill binding/AI/Strong Type/quest content census in oracle-vectors/npc-content-audit.json; Grand Boss 12-row overlay audit in npc-template-content.json.
- Gap status: `partial`
- Issue: [#351](https://github.com/TON14/L2Solo/issues/351)
- Cross domains: D3, D4, D8
- Plan: Grand Boss overlay fixed (issue 328); RaidBossBalance policy (issue 335), service NPCs 8126/90001/90002, skill catalogue composition and AI types (issue 351); spawn counts/ordinals (issue 215); NPC skills execution (issues 191/192).

##### `D7.data-content-audits` - Data/content audits

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Data/content audits
- In scope: yes
- Formula: Cross-reference integrity, hash manifest and audit coverage metrics for D7 content.
- Model: Data audit model + oracle vectors (oracle-vectors/content-audit.json).
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-world-data / data audit scripts; row owner: lead
- Public citations: `l2solo-data-items-tree`, `l2solo-data-npcs-tree`, `l2solo-data-recipe-quests`, `l2solo-js-datacache`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/content-audit.json`
- Rust implementation: Discovery target: l2-world-data loaders and data audit scripts.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/WorldDataNative.js, src/GameServer/Item/ItemTemplateIndex.js, src/GameServer/Knowledge/GameDataCatalogue.js, src/GameServer/Knowledge/SpawnCatalog.js
- Data audit: Cross-ref closure, 13-file hash manifest and coverage metrics in oracle-vectors/content-audit.json.
- Gap status: `partial`
- Issue: [#288](https://github.com/TON14/L2Solo/issues/288)
- Cross domains: D2, D8
- Plan: Issue 288 tracks Phase 2 regression matrix expansion; resolve 62/123 recipe-source item refs (issue 318) and disabled-reason drift (issue 327); maintain unchecked ledger in gap-report.md.

##### `npc.grand_boss_overlay` - Grand Boss overlay NPC templates replace placeholder rows

- Rule mapping: registry rule `npc.grand_boss_overlay`
- Area: NPC skills, spawns and templates
- In scope: yes
- Formula: template[selfId] = overlay.npcs row, replacing the base/placeholder row for every overlay id; effectiveMaxHp = max(1, round_half_up(maxHp * strongTypeMaxHpMul + maxHpAdd)) with strongTypeMaxHpMul = 1.0 and maxHpAdd = 0 because no Strong Type binding targets the 12 ids; base kill EXP = level^2 * rewards.exp * strongTypeMaxHpMul and SP = rewards.sp * strongTypeMaxHpMul; the pre-cutover RaidBossBalance 0.75 weakening is NOT applied (issue 335 decision pending). Examples: 12001 Queen Ant 229898 HP / 329 pAtk / 1615 pDef / 1362.209375 exp coefficient / 140740 SP (base EXP 2,179,535); 12052 Core 162561 / 535 / 2226 / 816.5628 / 153786 (base EXP 2,041,407); 12169 Orfen 325124 / 553 / 2226 / 816.5628 / 153786 (base EXP 2,041,407).
- Model: No Lean model: overlay data replacement and data audit pinned by oracle vectors and Rust loader/combat tests; runtime f64 combat and EXP/SP effects are tested-only.
- C4 authority: C4/Lisvus pinned public data (data/RaidBoss/c4_grand_bosses.json revision fdc7e33a with sourceHashes, cross-checked against public Lisvus npc.sql/npcskills.sql) > pre-cutover L2Solo DataCache/GrandBossRules reference ordering; RaidBossBalance 0.75 is an L2Solo balance policy tracked by issue 335 and is not applied.
- Semantic owner: l2-server data_loader NpcTemplate loading and hot combat/EXP/SP coefficient consumers; row owner: m5-boss
- Public citations: `l2solo-data-grand-bosses`, `l2solo-js-ai-data`, `l2solo-js-datacache`, `l2solo-js-grand-boss-rules`, `l2solo-js-grand-boss-runtime`, `l2solo-js-mob-experience`, `l2solo-js-npc`, `l2solo-js-npc-skills`, `l2solo-js-npc-traits`, `l2solo-js-npcs-data`, `l2solo-js-raid-boss-balance`, `lisvus-npc-sql`, `lisvus-npcskills-sql`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/npc-template-content.json`
- Rust implementation: runtime: `crates/l2-server/src/data_loader.rs::apply_grand_boss_npc_overlay`, `crates/l2-server/src/data_loader.rs::load_from_dir`, `crates/l2-server/src/data_loader.rs::parse_npc_template`, `crates/l2-server/src/game_server/npc_world.rs::spawn_instance_from_blueprint`, `crates/l2-server/src/game_server/progression.rs::grant_kill_experience`, `crates/l2-server/src/game_server/combat.rs::tick_single_npc_combat`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/DataCache.js`, `src/GameServer/RaidBoss/GrandBossRules.js`, `src/GameServer/RaidBoss/RaidBossBalance.js`, `src/GameServer/RaidBoss/GrandBossRuntime.js`, `src/GameServer/Npc/NpcTraits.js`, `src/GameServer/Npc/Npc.js`, `src/GameServer/Npc/NpcSkills.js`, `src/GameServer/Progression/MobExperience.js`, `data/Npcs/npcs.json`, `data/Npcs/ai.json`, `data/RaidBoss/c4_grand_bosses.json`; symbols `npcs`, `epicNpcIds`, `weakenTemplates`, `RAID_ENTITY_SCALE`, `isGrandBoss`, `isEncounterNpc`, `respawnDelayMs`, `isUndead`, `fetchAcquiredExp`, `fetchRewardSp`, `prepareThreats`, `rewards`, `gapFactor`
- Data audit: Read-only audit in oracle-vectors/npc-template-content.json (19 vectors: 12 per-row overlay vs placeholder comparisons, data anchor, public Lisvus cross-check, load-order replacement, Strong Type non-application, pre-cutover RaidBossBalance residual, reward basis and residual overlay section census (wired traits.race/undead and passive skillRows versus active-skill/AI/encounter residuals)) with public reference extract verification/c4/data-audit/grand-boss-lisvus-reference.json. Data file SHA-256 5cb195450d2c71f633804549444dec805f6596364950a687760eef095e9bf2 pinned to commit 669313fbd and public Lisvus revision fdc7e33a with 7 sourceHashes (npc.sql fa33458e..., npcskills.sql 5d42d74a...). All 12 rows match public Lisvus npc.sql on name/level/kind/AI/base stats/hp/mp/hpreg/patk/pdef/matk/mdef/atkspd/matkspd/attack range/rhand/lhand/armor/walk/run/faction/helpRadius/collision/sp; fullExp equals level^2 * overlay exp coefficient (2,179,535 for 12001; 2,041,407 for 12052/12169; 0 for the 9 minions); isUndead matches traits.race for 12054/12055; revHp equals Lisvus hpreg for all 12 and MEN=80 revMp values are the pre-existing #204 scaling; 39 overlay skillRows equal 36 Lisvus npcskills.sql rows plus 3 scripted heals (4020/4024/4516); 0 Strong Type bindings for the 12 ids in overlay or data/Npcs/Skills plus c4-quest-npcs.json; all 12 ids exist in the 3,750 base data ids and are replaced (not duplicated). Evidence: `verification/c4/oracle-vectors/npc-template-content.json`, `verification/c4/data-audit/grand-boss-lisvus-reference.json`
- Gap status: `partial` - Overlay templates replace the 12 placeholder rows and drive hot combat stats, max HP, hostile/raidBoss flags, clan metadata and kill EXP/SP coefficients without Strong Type double-scaling or the unported RaidBossBalance 0.75 scale. Overlay `traits.race`/`NpcTraits.isUndead` and passive `skillRows` are wired by the stacked D3a target/PvP slice: 12054 Death Knight and 12055 Death Wraith are undead (365 loaded undead templates total), and overlay/passive skillRows supply 12001 Queen Ant bowWpnVuln 0.2 + fireVuln 1.5, 12169 Orfen bowWpnVuln 0.2 + fireVuln 2.0 and 12054/12055 holyVuln 1.2 (960 passive-modified templates). Remaining overlay surfaces are active skill execution/catalogue composition for the 39 skillRows and 11 skillTemplates (D7-G12, issues 191/192/293), template grandBoss/raidCurse/ai flags and AI assignment (D7-G13), grandBossOwnerId/minions/ambientSpawns/respawnHours/locations encounter runtime (D4), and the RaidBossBalance 0.75 policy decision (issue 335).
- Issue: [#328](https://github.com/TON14/L2Solo/issues/328)
- Cross domains: D3, D4, D8
- Plan: Remaining follow-ups: (1) resolve RaidBossBalance 0.75 policy under issue 335 and apply after the overlay if ported; (2) load overlay active skillRows/skillTemplates with the NPC active-skill catalogue/execution once it exists (passive skillRows already feed the D3a target/PvP and Strong Type loaders; issues 191/192/293); (3) model template grandBoss/raidCurse/ai fields/AI assignment and D4 grandBossOwnerId/minion/spawn/respawn/location runtime; (4) optional Mobius C4 per-row cross-check (Mobius C4 uses different NPC ids for these bosses, so Lisvus npc.sql is the primary public reference here).

##### `quest.registry_activation` - Quest registry activation, disabled reasons and family counts

- Rule mapping: registry rule `quest.registry_activation`
- Area: Quest runtime and state
- In scope: yes
- Formula: Every active entry in the pre-cutover quest registry is either registered with a dispatchable handler or carries an explicit disabled reason; registry sets, disabled reasons and handler counts must agree with pre-cutover JS and content availability. Audited: 180 defined (5 beginner, 36 low-level, 82 scripted, 17 mid, 25 second-prof, 5 forest, 7 recipe, 1 third-prof, 2 clan), 16 disabled (all scripted), 164 active; native registers 41 (beginner+low-level), so 123 are missing; handles_npc hides links for non-declarative quest NPCs.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-quest-core engines and l2-server quests/npc_world paths; row owner: cov-d67
- Public citations: `l2solo-js-quest-registry`, `l2solo-js-quest-service`, `l2solo-js-quest-state`, `l2solo-js-quest-step`, `l2solo-js-declarative-quest`, `l2solo-js-quest-abort`, `l2solo-js-quest-list`, `l2solo-js-npc-talk`, `l2solo-js-spawn-npcs`, `l2solo-js-npc-object-index`, `l2solo-rust-quest-declarative`, `l2solo-rust-quest-low-level`, `l2solo-rust-quest-beginner`, `l2solo-js-scripted-quest`, `l2solo-js-mid-quest`, `l2solo-js-second-prof-quest`, `l2solo-js-forest-watch`, `l2solo-js-recipe-contract`, `l2solo-js-third-prof-trial`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/quest-runtime-state.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/quests.rs::build`, `crates/l2-server/src/game_server/npc_dialog.rs::on_npc_talk`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Quest/QuestRegistry.js`, `src/GameServer/Quest/QuestService.js`; symbols `entries`, `activeQuests`, `handlesNpc`
- Data audit: Registry audit in oracle-vectors/quest-runtime-state.json: 180 defined / 16 disabled / 164 active / 41 registered / 123 unregistered; stale disabled reasons Q35/Q38/Q39 and partly Q32 (issue 327). Evidence: `verification/c4/oracle-vectors/quest-runtime-state.json`
- Gap status: `open` - Native registers only beginner and low-level declarative handlers; scripted/mid/second-prof/forest/recipe/third/clan families are unreachable live and handled NPC links are hidden (issue 327; second-prof/clan tracked in issue 292).
- Issue: [#327](https://github.com/TON14/L2Solo/issues/327)
- Cross domains: D1
- Plan: Add a registration manifest/audit test comparing active/disabled sets; register families incrementally with host adapters; update stale disabled reasons; re-enable Q35/Q38/Q39 after C4 confirmation (issue 327).

##### `quest.family_runtime_adapters` - Host adapters and action executors for non-declarative quest families

- Rule mapping: registry rule `quest.family_runtime_adapters`
- Area: Quest runtime and state
- In scope: yes
- Formula: Each non-declarative family needs a host adapter that builds its typed context from actor/DB/world/party/clan/pet/quest state, maps pure outcome actions to atomic host effects, and commits state/variables/items/EXP/SP/radar/spawn/class-transfer in the same observable order as pre-cutover JS. Required contexts: scripted (equipped weapon, formal cond, spoil flag, int vars), mid (PK count, sin-eater, active quest/NPC talk, kill level, owned spawns, Adena rate), second-prof (actor coords/mounted/weapon, active/target NPC, personal spawn/summon, pet/source/damage/skill/spoil/hatchling, Adena rate), forest (kills JSON, previous/next chapter), third-prof (class/cond/kills/target class), recipe (kills/reward choice/completed-once/required contract).
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-quest-core engines and l2-server quests/npc_world paths; row owner: cov-d67
- Public citations: `l2solo-js-quest-registry`, `l2solo-js-quest-service`, `l2solo-js-quest-state`, `l2solo-js-quest-step`, `l2solo-js-declarative-quest`, `l2solo-js-quest-abort`, `l2solo-js-quest-list`, `l2solo-js-npc-talk`, `l2solo-js-spawn-npcs`, `l2solo-js-npc-object-index`, `l2solo-rust-quest-declarative`, `l2solo-rust-quest-low-level`, `l2solo-rust-quest-beginner`, `l2solo-js-scripted-quest`, `l2solo-js-mid-quest`, `l2solo-js-second-prof-quest`, `l2solo-js-forest-watch`, `l2solo-js-recipe-contract`, `l2solo-js-third-prof-trial`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/quest-runtime-state.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/quests.rs::handle_bypass_quest`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Quest/QuestService.js`, `src/GameServer/Quest/ScriptedQuest.js`, `src/GameServer/Quest/MidQuest.js`, `src/GameServer/Quest/SecondProfQuest.js`; symbols `onKill`, `onAttack`, `onSkillSee`, `onSummonDeath`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `open` - No native host adapter for any non-declarative family; pure-core tests cover logic in isolation; unsupported actions are not silently represented in the host (issue 327/292).
- Issue: [#327](https://github.com/TON14/L2Solo/issues/327)
- Cross domains: D1, D5, D6
- Plan: Design one QuestAction/effect executor reused by families, implement context builders in dependency order and add per-family golden/live tests; make unsupported actions explicit (issue 327).

##### `quest.talk_selection` - Quest talk selection ordering and alternatives page

- Rule mapping: registry rule `quest.talk_selection`
- Area: Quest runtime and state
- In scope: yes
- Formula: NPC talk selection order: started quest first, else first non-completed quest, else first candidate; when the selected quest is not started and more than one non-completed candidate exists, show Available quests links (start/show_quest); after selecting, append Other quests links; emit QuestList when active entries change; hasTalk is read-only and must not advance state. talkQuests candidates require NPC in npcs, state started/completed or NPC in startNpcs, and canTalk(state, npc).
- Model: Clean-room C4Spec model with 9 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-quest-core engines and l2-server quests/npc_world paths; row owner: cov-d67
- Public citations: `l2solo-js-quest-registry`, `l2solo-js-quest-service`, `l2solo-js-quest-state`, `l2solo-js-quest-step`, `l2solo-js-declarative-quest`, `l2solo-js-quest-abort`, `l2solo-js-quest-list`, `l2solo-js-npc-talk`, `l2solo-js-spawn-npcs`, `l2solo-js-npc-object-index`, `l2solo-rust-quest-declarative`, `l2solo-rust-quest-low-level`, `l2solo-rust-quest-beginner`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/QuestRuntime.lean`; status `proven-component`; theorems `C4Spec.Proofs.QuestRuntime.talkCandidate_started`, `C4Spec.Proofs.QuestRuntime.talkCandidate_completed`, `C4Spec.Proofs.QuestRuntime.talkCandidate_created_start`, `C4Spec.Proofs.QuestRuntime.talkCandidate_created_nonstart`, `C4Spec.Proofs.QuestRuntime.showQuestAllowed_started`, `C4Spec.Proofs.QuestRuntime.showQuestAllowed_created_start`, `C4Spec.Proofs.QuestRuntime.showQuestAllowed_created_nonstart`, `C4Spec.Proofs.QuestRuntime.showQuestAllowed_unbound`, `C4Spec.Proofs.QuestRuntime.showQuestAllowed_iff`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/quest-runtime-state.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/quests.rs::talk_quests_for_npc`, `crates/l2-server/src/game_server/quests.rs::on_talk`, `crates/l2-server/src/game_server/quests.rs::has_talk`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Quest/QuestService.js`, `src/GameServer/World/Generics/NpcTalk.js`; symbols `talkQuests`, `questForNpc`, `onTalk`, `hasTalk`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `partial` - Declarative selection matches; native can_talk ignores npc_id for non-declarative families (D7-G7) and personalNpcs/questSpawn gating is absent (issue 327).
- Issue: [#327](https://github.com/TON14/L2Solo/issues/327)
- Cross domains: D1
- Plan: Add vectors/table tests for 0/1/multiple candidates and started/completed/created; add NPC-specific canTalk hook when non-declarative families land.

##### `quest.bypass_event_gating` - Quest bypass/event gating and talk candidate checks

- Rule mapping: registry rule `quest.bypass_event_gating`
- Area: Quest runtime and state
- In scope: yes
- Formula: A bypass -h quest <id> <event> is accepted only when an active NPC talk exists, the quest npcs contains the NPC, show_quest is permitted by the full talk candidate set, the event name is permitted by eventNpc for that NPC, personalNpcs allows the NPC when applicable, and the live NPC object belongs to the actor/quest if it is a quest spawn. eventNpc gating is stage-global; start is additionally gated by identity/prerequisites.
- Model: Clean-room C4Spec model with 9 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-quest-core engines and l2-server quests/npc_world paths; row owner: cov-d67
- Public citations: `l2solo-js-quest-registry`, `l2solo-js-quest-service`, `l2solo-js-quest-state`, `l2solo-js-quest-step`, `l2solo-js-declarative-quest`, `l2solo-js-quest-abort`, `l2solo-js-quest-list`, `l2solo-js-npc-talk`, `l2solo-js-spawn-npcs`, `l2solo-js-npc-object-index`, `l2solo-rust-quest-declarative`, `l2solo-rust-quest-low-level`, `l2solo-rust-quest-beginner`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/QuestRuntime.lean`; status `proven-component`; theorems `C4Spec.Proofs.QuestRuntime.talkCandidate_started`, `C4Spec.Proofs.QuestRuntime.talkCandidate_completed`, `C4Spec.Proofs.QuestRuntime.talkCandidate_created_start`, `C4Spec.Proofs.QuestRuntime.talkCandidate_created_nonstart`, `C4Spec.Proofs.QuestRuntime.showQuestAllowed_started`, `C4Spec.Proofs.QuestRuntime.showQuestAllowed_created_start`, `C4Spec.Proofs.QuestRuntime.showQuestAllowed_created_nonstart`, `C4Spec.Proofs.QuestRuntime.showQuestAllowed_unbound`, `C4Spec.Proofs.QuestRuntime.showQuestAllowed_iff`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/quest-runtime-state.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/quests.rs::handle_bypass_quest`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Quest/QuestService.js`, `src/GameServer/Quest/QuestRegistry.js`, `src/GameServer/World/NpcObjectIndex.js`; symbols `onEvent`, `eventNpc`, `find`, `isIndexed`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `partial` - Confirmed static divergence: native accepts show_quest for Q325 at non-start NPC 7434 where pre-cutover talkQuests rejects it (D7-G7); personalNpcs and quest-spawn ownership checks are absent (issue 327).
- Issue: [#327](https://github.com/TON14/L2Solo/issues/327)
- Cross domains: D4
- Plan: Gate show_quest by talkQuests/start-NPC ownership; add personalNpcs/questSpawn checks and negative tests (issue 327).

##### `quest.hook_dispatch` - Quest kill/party/attack/skill/summon hook dispatch and ownership

- Rule mapping: registry rule `quest.hook_dispatch`
- Area: Quest runtime and state
- In scope: yes
- Formula: Hooks run only for started quests and the right actor: onKill only for a living killer with quest-spawn owner/quest filters; party recipients are eligible when alive/online/in-world/within 2500 2D and |z| <= 400; a rewarded set (EXP>0 or SP>0) controls partyKillCredit opt-in; bots are excluded from party quest credit; onAttack resolves damage before HP/death changes and redirects foreign attackers to the summon/quest owner; onSkillSee only for landed Spoil/Spoil Festival targets that are alive and sourced by the actor; onSummonDeath for the owner active quests; QuestList is synced after hooks when the active set changes.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-quest-core engines and l2-server quests/npc_world paths; row owner: cov-d67
- Public citations: `l2solo-js-quest-service`, `l2solo-js-npc-died`, `l2solo-js-npc-received-hit`, `l2solo-js-spoil-sweep`, `l2solo-js-quest-list`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/quest-runtime-state.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/quests.rs::on_npc_kill`, `crates/l2-server/src/game_server/quests.rs::on_npc_attacked`, `crates/l2-server/src/game_server/quests.rs::on_skill_see`, `crates/l2-server/src/game_server/quests.rs::on_summon_death`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Quest/QuestService.js`; symbols `onKill`, `onPartyKill`, `onAttack`, `onSkillSee`, `onSummonDeath`, `awardKillProgress`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `partial` - Hook infrastructure has production callers but only the cfg(test) hook exposes attack/skill/summon paths; no live non-declarative family uses them, and rewarded-set/partyKillCredit/bot-exclusion/quest-spawn ownership are incomplete (issue 327/292; D1 E4 #298).
- Issue: [#327](https://github.com/TON14/L2Solo/issues/327)
- Cross domains: D1, D5
- Plan: Coordinate with D1 quest.kill_credit; implement the rewarded/partyKillCredit filter and quest-spawn ownership; add live tests for Q216/Q230/Q421 once registered.

##### `quest.client_journal_condition` - QuestList journal filtering and client condition

- Rule mapping: registry rule `quest.client_journal_condition`
- Area: Quest runtime and state
- In scope: yes
- Formula: QuestList contains started quests with clientJournal !== false and registered handlers; the condition value is clientCondition(state) when defined, else the numeric cond variable; QuestList is sent on login and after any hook/talk/event/abort that changes the active set; a persisted started row without a registered handler is not shown. Forest-watch sets clientJournal false; second-profession defines clientCondition.
- Model: Clean-room C4Spec model with 3 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-quest-core engines and l2-server quests/npc_world paths; row owner: cov-d67
- Public citations: `l2solo-js-quest-service`, `l2solo-js-quest-list`, `l2solo-js-forest-watch`, `l2solo-js-second-prof-quest`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/QuestRuntime.lean`; status `proven-component`; theorems `C4Spec.Proofs.QuestRuntime.journalEntry_visible`, `C4Spec.Proofs.QuestRuntime.journalEntry_hidden`, `C4Spec.Proofs.QuestRuntime.journalEntry_unregistered`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/quest-runtime-state.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/quests.rs::active_quest_entries`, `crates/l2-server/src/game_server/quests.rs::on_quest_list`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Quest/QuestService.js`, `src/GameServer/Network/Request/QuestList.js`; symbols `active`, `clientCondition`, `clientJournal`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `partial` - Native active_quest_entries uses only the cond variable and has no per-family client_condition/client_journal overrides; non-declarative families cannot represent their journal rules (D7-G8, issue 327).
- Issue: [#327](https://github.com/TON14/L2Solo/issues/327)
- Cross domains: D1
- Plan: Add client_condition/client_journal overrides to QuestHandler and per-family tests (Q420/Q421, forest) plus an unregistered-row behavior test.

##### `quest.abort_cleanup` - QuestAbort cleanup, receipt/counter retention and status reset

- Rule mapping: registry rule `quest.abort_cleanup`
- Area: Quest runtime and state
- In scope: yes
- Formula: QuestAbort on a started quest invokes the family onAbort; declarative on_abort returns a CAS step to state created, taking all unequipped held quest items, retaining non-empty reward receipt variables plus completions and cashouts; if a family has no custom abort the pre-cutover fallback takes unequipped held items and resets created; CAS/DB failure sends ActionFailed and leaves state unchanged with no QuestList; aborting a non-started or missing quest does not consume items and answers with a fresh QuestList; a successful abort answers with a fresh QuestList after the state change.
- Model: Clean-room C4Spec model with 8 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-quest-core engines and l2-server quests/npc_world paths; row owner: cov-d67
- Public citations: `l2solo-js-quest-abort`, `l2solo-js-quest-step`, `l2solo-js-quest-state`, `l2solo-js-declarative-quest`, `l2solo-rust-quest-declarative`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/QuestRuntime.lean`; status `proven-component`; theorems `C4Spec.Proofs.QuestRuntime.abortKeeps_receipt`, `C4Spec.Proofs.QuestRuntime.abortKeeps_completions`, `C4Spec.Proofs.QuestRuntime.abortKeeps_cashouts`, `C4Spec.Proofs.QuestRuntime.abortKeeps_other`, `C4Spec.Proofs.QuestRuntime.finishStatus_repeatable`, `C4Spec.Proofs.QuestRuntime.finishStatus_nonrepeatable`, `C4Spec.Proofs.QuestRuntime.rewardGranted_absent`, `C4Spec.Proofs.QuestRuntime.rewardGranted_present`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/quest-runtime-state.json`
- Rust implementation: pureCore: `crates/l2-quest-core/src/declarative.rs::on_abort`; runtime: `crates/l2-server/src/game_server/quests.rs::on_quest_abort`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Network/Request/QuestAbort.js`, `src/GameServer/Quest/QuestStep.js`; symbols `QuestAbort`, `abandon`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `partial` - Declarative abort/reclaim matches; no test for kept receipt/counter variables or equipped-item exclusion beyond Q258, and non-declarative family abort paths are unregistered (issue 327/292). Vectors now encode QuestList only after a successful abort; CAS failure sends ActionFailed only.
- Issue: [#327](https://github.com/TON14/L2Solo/issues/327)
- Cross domains: D1
- Plan: Add abort vectors for receipt/counter retention and equipped-item exclusion; coordinate D1 quest.state_machine; add family abort tests (Q325/Q226/Q414/Q501/Q503).

##### `quest.first_profession_transfer` - First-profession quest transfer atomicity and eligibility

- Rule mapping: registry rule `quest.first_profession_transfer`
- Area: Quest runtime and state
- In scope: yes
- Formula: Scripted first-profession quests emit AwardFirstProfession { targetClassId, failLevelHtml, failOtherHtml } only on the verified final hand-in; the host performs ClassTransfer.transfer(session, targetClassId, { firstProfessionOnly: true }): target in the first-profession map for the current class and level >= 20; persistence updates class id, then refreshes skills/stats/vitals and broadcasts packets; on persistence failure the old class is restored; quest completion must not commit if the transfer fails; failure HTML is returned for level/other reasons.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-quest-core engines and l2-server quests/npc_world paths; row owner: cov-d67
- Public citations: `l2solo-js-scripted-quest`, `l2solo-js-quest-service`, `l2solo-js-quest-state`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/quest-runtime-state.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/admin.rs::handle_bypass_change_class`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Quest/ScriptedQuest.js`, `src/GameServer/Quest/QuestService.js`; symbols `awardFirstProfession`, `transfer`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `open` - Native admin change-class covers level/eligibility/refresh, but there is no quest transfer action and no scripted family runtime; quest completion ordering is unimplemented (D7-G1, issue 327).
- Issue: [#327](https://github.com/TON14/L2Solo/issues/327)
- Cross domains: D1
- Plan: Expose a first-profession-only transfer entry point reusable from quests; test level<20, wrong-class, persistence rollback and quest completion ordering; keep admin bypass parity.

##### `quest.quest_spawn_ownership` - Dynamic quest-spawn ownership and radar lifetime

- Rule mapping: registry rule `quest.quest_spawn_ownership`
- Area: Quest runtime and state
- In scope: yes
- Formula: QuestState.addSpawn/spawnQuestNpc creates a dynamic NPC at the actor location (or explicit coords) with ownerId=actor, questId, optional despawnDelay; it has no static respawn entry and only the owner quest progress sees it; despawnQuestNpc/timer removes it and its grid/AoI visibility; addRadar/removeRadar store session-local waypoint keys and send arming/visible/remove packets without durable persistence; Q501 chest template uses ClanAllianceRules.CHEST_HP; quest-exclusive spawns are excluded from the static catalogue.
- Model: Clean-room C4Spec model with 4 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-quest-core engines and l2-server quests/npc_world paths; row owner: cov-d67
- Public citations: `l2solo-js-spawn-npcs`, `l2solo-js-quest-state`, `l2solo-js-quest-service`, `l2solo-js-npc-object-index`, `l2solo-js-clan-alliance-rules`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/QuestRuntime.lean`; status `proven-component`; theorems `C4Spec.Proofs.QuestRuntime.questSpawnOwnedBy_match`, `C4Spec.Proofs.QuestRuntime.questSpawnOwnedBy_other_actor`, `C4Spec.Proofs.QuestRuntime.questSpawnOwnedBy_other_quest`, `C4Spec.Proofs.QuestRuntime.questSpawnOwnedBy_iff`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/quest-runtime-state.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/npc_world.rs::spawn_initial_npcs`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/World/Generics/SpawnNpcs.js`, `src/GameServer/Quest/QuestState.js`, `src/GameServer/World/NpcObjectIndex.js`; symbols `spawnQuestNpc`, `despawnQuestNpc`, `clearQuestSpawn`, `addSpawn`, `addRadar`, `removeRadar`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `open` - No dynamic quest-spawn or radar API in native npc_world/quests; many quest metadata entries require it (Q226/Q230/Q275/Q340/Q414/Q416/Q417/Q420/Q421); 7989 (Q340 chest) has a template but no static spawn (D7-G6, issue 327).
- Issue: [#327](https://github.com/TON14/L2Solo/issues/327)
- Cross domains: D4
- Plan: Add dynamic quest-spawn/despawn and session radar state; add ownership filters to talk/kill/attack/event paths; port Q340/Q226 first as vertical tests; cross-link D4 spawn.managed_spawns.

##### `quest.declarative_requirements` - Declarative quest requirements, start gating and can_talk

- Rule mapping: registry rule `quest.declarative_requirements`
- Area: Quest rewards and representative quest invariants
- In scope: yes
- Formula: Declarative quest requirements, start gating and can_talk: identity requires level >= min_level, optional exact race, optional races/classes; holds_prerequisite requires at least one item from required_any to be present (any-of, not all-of; an empty required_any holds); allowed = identity && prerequisite; start is allowed only when status is not started/completed; start sets cond=1, gives start_items and emits ItemSound.quest_accept; can_talk returns started/completed/identity (not prerequisite); not-started talk at the start NPC only offers Accept when allowed; identity-without-prerequisite returns a required-items page; otherwise a level/race/class refusal page.
- Model: Clean-room C4Spec model with 6 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-quest-core quest definitions/engines and l2-server quest reward paths; row owner: cov-d67
- Public citations: `l2solo-js-declarative-quest`, `l2solo-js-quest-state`, `l2solo-js-quest-step`, `l2solo-rust-quest-declarative`, `l2solo-rust-quest-low-level`, `l2solo-rust-quest-beginner`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/QuestRuntime.lean`; status `proven-component`; theorems `C4Spec.Proofs.QuestRuntime.canStart_created`, `C4Spec.Proofs.QuestRuntime.canStart_started`, `C4Spec.Proofs.QuestRuntime.canStart_completed`, `C4Spec.Proofs.QuestRuntime.canStart_prereq_missing`, `C4Spec.Proofs.QuestRuntime.canStart_identity_missing`, `C4Spec.Proofs.QuestRuntime.canStart_iff`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/quest-declarative.json`
- Rust implementation: pureCore: `crates/l2-quest-core/src/declarative.rs::can_talk`, `crates/l2-quest-core/src/declarative.rs::on_talk`; runtime: `crates/l2-server/src/game_server/quests.rs::on_talk`, `crates/l2-server/src/game_server/quests.rs::handle_bypass_quest`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Quest/DeclarativeQuest.js`; symbols `onTalk`, `onEvent`, `canTalk`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `closed` - All 41 live declarative quests use the shared engine; boundary vectors added (including any-of two-item required_any cases). Event gating divergence is tracked under quest.bypass_event_gating.
- Issue: none
- Cross domains: D1
- Plan: Keep boundary vectors with the declarative engine and add cases when new families are ported; no runtime fix needed for the requirement paths.

##### `quest.declarative_drop_rules` - Declarative kill-drop chance, caps, outcomes, side drops and transforms

- Rule mapping: registry rule `quest.declarative_drop_rules`
- Area: Quest rewards and representative quest invariants
- In scope: yes
- Formula: On kill only a started quest current stage of type KILL_COLLECT/COLLECT is eligible; if the current stage is not such, the immediately previous stage is eligible only when keep_dropping and of that type. Only drops whose npc equals the killed NPC apply. Per drop: cascade iterates specs skipping at cap and rolls rng() < chance (exact >= miss), giving 1 and advancing cond when all objectives met (not carried); items gives one per successful roll with budgets across multi-item goals; outcomes are probability masses consumed sequentially (roll -= outcome.chance; if roll < 0 pick item), so no drop occurs when the roll is not inside any outcome mass (total mass may be < 1; there is no fallback); amounts are also probability masses consumed sequentially with the last amount as fallback; cap = drop.cap or matching objective amount or i64::MAX; after outcome selection the drop chance is rolled (rng() >= drop_chance => none) and amount is clamped to remaining cap; side_drops add 1 when rng() < chance; transforms consume from when combined >= count, keep excess unless consume_all, give to amount, set next_cond; caps use held counts; sound is quest_itemget unless complete then quest_middle; no inventory slot/capacity roll.
- Model: Clean-room C4Spec.QuestRuntime model: outcomeSelect consumes probability masses sequentially and returns Option Nat (none = no drop; no fallback), with audited theorems outcomeSelect_singleton, outcomeSelect_two_first and outcomeSelect_two_second (including the no-drop branch); drop-roll/cap/outcome vectors pin exact boundaries and no-drop cases; f64 RNG stream and runtime stage selection remain tested-only.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-quest-core quest definitions/engines and l2-server quest reward paths; row owner: cov-d67
- Public citations: `l2solo-js-declarative-quest`, `l2solo-js-quest-state`, `l2solo-js-quest-step`, `l2solo-rust-quest-declarative`, `l2solo-rust-quest-low-level`, `l2solo-rust-quest-beginner`, `l2solo-js-npc-died`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/QuestRuntime.lean`; status `proven-component`; theorems `C4Spec.Proofs.QuestRuntime.dropRollHits_iff`, `C4Spec.Proofs.QuestRuntime.dropAmountClamp_full`, `C4Spec.Proofs.QuestRuntime.dropAmountClamp_partial`, `C4Spec.Proofs.QuestRuntime.dropAmountClamp_capped`, `C4Spec.Proofs.QuestRuntime.dropAmountClamp_le_amount`, `C4Spec.Proofs.QuestRuntime.dropAmountClamp_le_remaining`, `C4Spec.Proofs.QuestRuntime.dropAmountClamp_never_exceeds_cap`, `C4Spec.Proofs.QuestRuntime.outcomeSelect_singleton`, `C4Spec.Proofs.QuestRuntime.outcomeSelect_two_first`, `C4Spec.Proofs.QuestRuntime.outcomeSelect_two_second`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/quest-declarative.json`
- Rust implementation: pureCore: `crates/l2-quest-core/src/declarative.rs::on_kill`; runtime: `crates/l2-server/src/game_server/quests.rs::on_npc_kill`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Quest/DeclarativeQuest.js`, `src/GameServer/Actor/Generics/NpcDied.js`; symbols `onKill`, `onNpcDied`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `closed` - Declarative drop paths are live for 41 quests; vectors pin deterministic RNG sequences, no-drop boundaries, mass-based outcomes/amounts and caps. Inventory capacity/slot checks are not part of the drop roll (D1 item rules own takes/capacity).
- Issue: none
- Cross domains: D1
- Plan: Keep deterministic RNG vectors and extend them when new drop branches/content are added; audit representative drop tables against public references.

##### `quest.declarative_deliver_gather` - Declarative deliver, gather, once-reward and reissue semantics

- Rule mapping: registry rule `quest.declarative_deliver_gather`
- Area: Quest rewards and representative quest invariants
- In scope: yes
- Formula: run_deliver checks all takes available, adds consume_all held quantities to takes, takes rewards on completion (or gives offer.gives on intermediate deliveries), grants beginner_reward only on finish, grants once_reward only when receipt reward:<key> is absent and sets the receipt var, advances cond when stage deliveries objectives are met by held-minus-takes-plus-gives (or unconditionally when no deliveries field), sets cond=0 and increments completions on finish; finish status completed for non-repeatable, created for repeatable; sounds quest_finish/quest_middle. run_gather returns none if all gives are already held or takes missing; otherwise exchanges takes for gives, increments cond when objectives met, returns a page describing next/current stage and quest_middle/quest_itemget. run_reissue gives recovery items only when takes are missing.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-quest-core quest definitions/engines and l2-server quest reward paths; row owner: cov-d67
- Public citations: `l2solo-js-declarative-quest`, `l2solo-js-quest-state`, `l2solo-js-quest-step`, `l2solo-rust-quest-declarative`, `l2solo-rust-quest-low-level`, `l2solo-rust-quest-beginner`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/quest-declarative.json`
- Rust implementation: pureCore: `crates/l2-quest-core/src/declarative.rs::on_talk`, `crates/l2-quest-core/src/declarative.rs::on_event`; runtime: `crates/l2-server/src/game_server/quests.rs::on_talk`, `crates/l2-server/src/game_server/quests.rs::handle_bypass_quest`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Quest/DeclarativeQuest.js`, `src/GameServer/Quest/QuestStep.js`; symbols `runDeliver`, `runGather`, `runReissue`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `closed` - Live for declarative quests; native apply_quest_step takes only unequipped items and has no capacity check (D1 item rules own those edges); no confirmed declarative logic bug in the discovery pass.
- Issue: none
- Cross domains: D1
- Plan: Keep deliver/gather/once/recovery vectors; coordinate capacity/trial-weapon with D1 quest.item_rewards; add repeatable completion + receipt retention tests.

##### `quest.declarative_exchange_convert` - Declarative exchange and convert_all semantics

- Rule mapping: registry rule `quest.declarative_exchange_convert`
- Area: Quest rewards and representative quest invariants
- In scope: yes
- Formula: An ExchangeDef is usable when the quest is started, cond == exchange.cond, event matches and (if has_takes_field) all explicit takes are held; otherwise it consumes all held quantities of listed consume_all ids; convert_all requires from held > 0, picks factor = min + floor(rng() * (max-min+1)) (span at least 1), consumes all from and gives to = amount * factor; require takes non-empty and affordable; reward is exchange.reward or direct gives; sets cond = next when defined; returns Your exchange is complete. page; no sound.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-quest-core quest definitions/engines and l2-server quest reward paths; row owner: cov-d67
- Public citations: `l2solo-js-declarative-quest`, `l2solo-js-quest-state`, `l2solo-js-quest-step`, `l2solo-rust-quest-declarative`, `l2solo-rust-quest-low-level`, `l2solo-rust-quest-beginner`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/quest-declarative.json`
- Rust implementation: pureCore: `crates/l2-quest-core/src/declarative.rs::on_event`, `crates/l2-quest-core/src/declarative.rs::on_talk`; runtime: `crates/l2-server/src/game_server/quests.rs::on_talk`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Quest/DeclarativeQuest.js`; symbols `onEvent`, `onTalk`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `closed` - Live for declarative quests; Adena rate and takes/capacity edges belong to D1; no confirmed logic mismatch in the discovery pass.
- Issue: none
- Cross domains: D1
- Plan: Keep exchange/convert_all factor/consume-all/next-cond vectors; data-audit representative exchange quests.

##### `quest.declarative_cashout_bonus` - Declarative cashout, bonuses, owned/hand-in extras and quit_pays

- Rule mapping: registry rule `quest.declarative_cashout_bonus`
- Area: Quest rewards and representative quest invariants
- In scope: yes
- Formula: Collect-stage cashout: takes all held items listed in prices; if none held and not finish, no step; total sums quantities of bonus_items (or all takes when empty) to test bonus_at; adena = sum(amount * unit price) + bonus_adena when paid and total >= bonus_at; bonuses add adena and optional gives when sold count for each listed item >= at and optional and second threshold; only_if_missing skips gives when the actor already holds the item; owned_bonuses add adena when the actor holds listed items; hand_in_extras take all held listed item when >0, add adena and can set cond=next; on finish/quit-pays, takes all unequipped quest items and pays; cashouts increments when paid; beginner_reward only when paid; cond set to 0 on finish else next; Adena scaled by quest_adena_rate; sound none.
- Model: Clean-room C4Spec model with 15 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-quest-core quest definitions/engines and l2-server quest reward paths; row owner: cov-d67
- Public citations: `l2solo-js-declarative-quest`, `l2solo-js-quest-state`, `l2solo-js-quest-step`, `l2solo-rust-quest-declarative`, `l2solo-rust-quest-low-level`, `l2solo-rust-quest-beginner`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/QuestRuntime.lean`; status `proven-component`; theorems `C4Spec.Proofs.QuestRuntime.rewardChoiceRoll_eq`, `C4Spec.Proofs.QuestRuntime.rewardChoiceSelect_singleton`, `C4Spec.Proofs.QuestRuntime.rewardChoiceSelect_two_first`, `C4Spec.Proofs.QuestRuntime.rewardChoiceSelect_two_second`, `C4Spec.Proofs.QuestRuntime.ifOwnedBranch_zero`, `C4Spec.Proofs.QuestRuntime.ifOwnedBranch_one`, `C4Spec.Proofs.QuestRuntime.ifOwnedBranch_positive`, `C4Spec.Proofs.QuestRuntime.cashoutAdena_eq`, `C4Spec.Proofs.QuestRuntime.cashoutAdena_ge_sum`, `C4Spec.Proofs.QuestRuntime.cashoutAdena_no_bonus`, `C4Spec.Proofs.QuestRuntime.cashoutAdena_with_bonus`, `C4Spec.Proofs.QuestRuntime.rewardAdena_eq`, `C4Spec.Proofs.QuestRuntime.rewardAdena_zero_rate`, `C4Spec.Proofs.QuestRuntime.rewardAdena_one_rate`, `C4Spec.Proofs.QuestRuntime.rewardAdena_integer_rate`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/quest-declarative.json`
- Rust implementation: pureCore: `crates/l2-quest-core/src/declarative.rs::on_talk`, `crates/l2-quest-core/src/declarative.rs::on_event`, `crates/l2-quest-core/src/declarative.rs::on_abort`; runtime: `crates/l2-server/src/game_server/quests.rs::on_talk`, `crates/l2-server/src/game_server/quests.rs::on_quest_abort`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Quest/DeclarativeQuest.js`, `src/GameServer/Quest/QuestStep.js`; symbols `cashout_step`, `onTalk`, `onEvent`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `closed` - Live for declarative quests; Adena rate comes from D1 quest.adena_scaling; vectors add bonus/owned/hand-in/quit-pays and fractional rate ties.
- Issue: none
- Cross domains: D1
- Plan: Keep cashout vectors including fractional Adena rate ties and i64 saturation; audit representative Adena/price tables against public references.

##### `quest.declarative_reward_choice` - Declarative weighted reward choice, if_owned and authored EXP/SP precedence

- Rule mapping: registry rule `quest.declarative_reward_choice`
- Area: Quest rewards and representative quest invariants
- In scope: yes
- Formula: Reward computation chooses the if_owned yes/no branch by ctx.count(item) > 0; if choices are non-empty, rolls r = rng() * total_weight and walks choices subtracting weight, selecting the first with roll < 0, else last fallback; selects its items/Adena/per-item Adena/EXP/SP; per_item_adena adds count(item) * unit to Adena; Adena floor = floor(adena * quest_adena_rate) and is only added when > 0; EXP uses authored_ref.exp when non-zero else chosen EXP; SP similarly; authored EXP/SP then flow through D1 quest.reward_scaling and caps.
- Model: Clean-room C4Spec model with 15 audited component theorems; runtime f64/data/state paths are pinned by oracle vectors and remain unrefined.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-quest-core quest definitions/engines and l2-server quest reward paths; row owner: cov-d67
- Public citations: `l2solo-js-declarative-quest`, `l2solo-js-quest-state`, `l2solo-js-quest-step`, `l2solo-rust-quest-declarative`, `l2solo-rust-quest-low-level`, `l2solo-rust-quest-beginner`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/QuestRuntime.lean`; status `proven-component`; theorems `C4Spec.Proofs.QuestRuntime.rewardChoiceRoll_eq`, `C4Spec.Proofs.QuestRuntime.rewardChoiceSelect_singleton`, `C4Spec.Proofs.QuestRuntime.rewardChoiceSelect_two_first`, `C4Spec.Proofs.QuestRuntime.rewardChoiceSelect_two_second`, `C4Spec.Proofs.QuestRuntime.ifOwnedBranch_zero`, `C4Spec.Proofs.QuestRuntime.ifOwnedBranch_one`, `C4Spec.Proofs.QuestRuntime.ifOwnedBranch_positive`, `C4Spec.Proofs.QuestRuntime.cashoutAdena_eq`, `C4Spec.Proofs.QuestRuntime.cashoutAdena_ge_sum`, `C4Spec.Proofs.QuestRuntime.cashoutAdena_no_bonus`, `C4Spec.Proofs.QuestRuntime.cashoutAdena_with_bonus`, `C4Spec.Proofs.QuestRuntime.rewardAdena_eq`, `C4Spec.Proofs.QuestRuntime.rewardAdena_zero_rate`, `C4Spec.Proofs.QuestRuntime.rewardAdena_one_rate`, `C4Spec.Proofs.QuestRuntime.rewardAdena_integer_rate`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/quest-declarative.json`
- Rust implementation: pureCore: `crates/l2-quest-core/src/declarative.rs::on_event`, `crates/l2-quest-core/src/declarative.rs::referenced_ids`; runtime: `crates/l2-server/src/game_server/quests.rs::on_talk`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Quest/DeclarativeQuest.js`, `src/GameServer/Quest/QuestStep.js`; symbols `computeRewards`, `RewardChoice`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `closed` - Live for declarative quests; D1 owns rate scaling and caps; vectors pin roll boundaries, fallback, if_owned, per-item Adena, authored EXP/SP precedence and fractional rate floor.
- Issue: none
- Cross domains: D1
- Plan: Keep choice vectors; audit authored reward rows across families (quest.authored_reward_data) and record reference divergences (issue 335).

##### `quest.authored_reward_data` - Authored quest reward rows and representative family invariants

- Rule mapping: registry rule `quest.authored_reward_data`
- Area: Quest rewards and representative quest invariants
- In scope: yes
- Formula: Per-quest authored reward data is integer and exact before rate scaling: first-profession active quests 401 and 403-418 award 3,200 EXP + class-path SP (Q402 no EXP/SP); Q003 item 956 only; Q011 22,787 EXP; Q215 77,382 EXP / 16,000 SP / 8x 7562 plus item; Q216 80,993/12,250/8x 7562 + item or 32,000/3,900 + item; Q303 2,000 EXP + 1,000 Adena; Q213 72,126/11,000; Q1002 100,000/4,000; Q1003 240,000/9,000. Quest reward item givens are not rate-scaled; authored Aquirements are exact before D1 rounding. Reference divergences Q003/Q215/Q216/Q402 are recorded against Lisvus/Mobius, not silently switched.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-quest-core quest definitions/engines and l2-server quest reward paths; row owner: cov-d67
- Public citations: `l2solo-js-quest-service`, `l2solo-js-quest-state`, `l2solo-js-quest-step`, `l2solo-rust-quest-declarative`, `l2solo-rust-quest-low-level`, `l2solo-rust-quest-beginner`, `l2solo-rust-quest-second-prof`, `l2solo-js-scripted-quest`, `l2solo-js-mid-quest`, `l2solo-js-forest-watch`, `l2solo-js-recipe-contract`, `l2solo-js-third-prof-trial`, `l2solo-data-recipe-quests`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/quest-content.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/quests.rs::on_npc_kill`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Quest/QuestService.js`, `src/GameServer/Quest/DeclarativeQuest.js`, `src/GameServer/Quest/QuestStep.js`; symbols `onKill`, `onTalk`, `apply`
- Data audit: Representative authored rows in oracle-vectors/quest-content.json: Q003/Q011/Q215/Q216/Q303/Q213/Q1002/Q1003/Q401/Q402/first-profession family; 6 existing reward regression tests and 22 reward-scaling vectors cover rate composition. Full per-quest reward audit across all 164 active quests remains unchecked (issue 218/335). Evidence: `verification/c4/oracle-vectors/quest-content.json`
- Gap status: `partial` - Reference divergences R-D7-1..4 (Q003/Q215/Q216/Q402) recorded; tests currently label Mobius/Lisvus choices as C4 without a tie-break decision; full authored reward audit for all families is unchecked (issues 218/335).
- Issue: [#218](https://github.com/TON14/L2Solo/issues/218)
- Cross domains: D1, D8
- Plan: Generate a reference-sourced authored-reward audit snapshot for all active families, resolve reference tie-breaks (issue 335), add representative rows for each family and record unchecked items in the gap report.

##### `quest.definition_integrity` - Declarative and family quest definition structural validation

- Rule mapping: registry rule `quest.definition_integrity`
- Area: Quest rewards and representative quest invariants
- In scope: yes
- Formula: Declarative definitions validate: non-empty name and stages; Choice stages have non-empty choices, non-empty events and non-finish next indices in 1..=stages.len; KillCollect has non-empty drops and positive-count objectives; Collect has drops, prices and NPC; Gather has sources with gives and objectives; Delivery stages have deliveries, objectives and non-empty takes; every drop chance/cascade/side/outcome chance is finite in (0,1]; JSON round-trip covers composite fields and rejects malformed shapes; IDs unique per family and metadata has non-empty names/NPCs/start NPCs.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-quest-core quest definitions/engines and l2-server quest reward paths; row owner: cov-d67
- Public citations: `l2solo-rust-quest-declarative`, `l2solo-rust-quest-low-level`, `l2solo-rust-quest-beginner`, `l2solo-js-declarative-quest`, `l2solo-js-quest-registry`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/quest-declarative.json`
- Rust implementation: pureCore: `crates/l2-quest-core/src/declarative.rs::validate`, `crates/l2-quest-core/src/declarative.rs::parse_definition_json`, `crates/l2-quest-core/src/declarative.rs::definition_to_json`; runtime: `crates/l2-server/src/game_server/quests.rs::build`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Quest/DeclarativeQuest.js`, `src/GameServer/Quest/QuestRegistry.js`; symbols `validate`, `validateDeclarativeJson`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `closed` - Declarative validator and JSON round-trip are tested; scripted/mid/second/forest/third/recipe content rely on structural meta checks only; validation alone is not content closure (missing items in recipe catalog are tracked under content.cross_reference_integrity).
- Issue: none
- Cross domains: D8
- Plan: Add a single validate_all_definitions audit covering every family metadata/ranges and referenced IDs; keep it in l2-quest-core or a data audit.

##### `quest.forest_watch_chain` - Forest-watch chapter chain, kill tracker and abandon semantics

- Rule mapping: registry rule `quest.forest_watch_chain`
- Area: Quest rewards and representative quest invariants
- In scope: yes
- Formula: Five forest-watch chapters Q1002-Q1006 form a chain: chapter 0 requires level >= 65; chapter i>0 requires the previous chapter completed; next_started_or_completed gates early access for later chapters; kills are tracked per chapter in JSON-encoded kills variable; on_kill updates count/objectives; talk/advance/abandon/confirm_abandon events; clientJournal false; decode_kills_var handles corrupt/negative/wrong-shape values; metadata derives NPCs/kill NPCs/item IDs from stage hunts/takes.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-quest-core quest definitions/engines and l2-server quest reward paths; row owner: cov-d67
- Public citations: `l2solo-js-forest-watch`, `l2solo-rust-quest-forest-watch`, `l2solo-js-npc-talk`, `l2solo-js-quest-list`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/quest-content.json`
- Rust implementation: runtime: `crates/l2-server/src/game_server/quests.rs::build`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Quest/ForestWatchQuests.js`, `src/GameServer/Quest/QuestService.js`; symbols `create`, `clientJournal`
- Data audit: No dedicated data table; vectors and source checks are recorded in the listed oracle vector files.
- Gap status: `open` - Pure forest_watch.rs has 0 unit tests and the family is not registered in native runtime; only Q1002/Q1003 reward rows are covered by scaling vectors (D7-G1/G14, issue 327).
- Issue: [#327](https://github.com/TON14/L2Solo/issues/327)
- Cross domains: D1
- Plan: Add unit tests for chain gating, kill tracker, corrupt kills JSON, abandon and rewards; register 1002-1006 with a forest adapter; data-audit chapter content against public references (issue 327).

##### `quest.recipe_field_contract` - High-grade recipe field contracts and Q1007-Q1013 content closure

- Rule mapping: registry rule `quest.recipe_field_contract`
- Area: Quest rewards and representative quest invariants
- In scope: yes
- Formula: Seven L2Solo High-Grade Recipe Field Contracts Q1007-Q1013 are built from C4 source quests 358/372/375/376/377/617/619: each defines start NPC, min level, ordered hunts (target NPC lists/counts), recipe pools (deduped recipe IDs from exchange outcomes that resolve as recipes), optional required prior contract (Q1013 requires Q1012), partyKillCredit for Q1010-Q1013, level eligibility, claim/abandon/confirm_abandon and reward pool selection; claims/abandons consume/reset kill vars; reward grants a recipe with inventory/weight/stack reservation; capacity failure messages quest_reward_slots/quest_reward_weight/quest_reward_stack; next-contract chaining.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-quest-core quest definitions/engines and l2-server quest reward paths; row owner: cov-d67
- Public citations: `l2solo-js-recipe-contract`, `l2solo-js-recipe-field-contracts`, `l2solo-data-recipe-quests`, `l2solo-data-items-tree`, `l2solo-js-c4-recipe-items`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/quest-content.json`
- Rust implementation: pureCore: `crates/l2-quest-core/src/recipe_contract.rs::can_start`, `crates/l2-quest-core/src/recipe_contract.rs::on_talk`, `crates/l2-quest-core/src/recipe_contract.rs::on_kill`; runtime: `crates/l2-server/src/game_server/quests.rs::build`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Quest/RecipeFieldContract.js`, `src/GameServer/Items/RecipeFieldContracts.js`; symbols `create`, `contracts`
- Data audit: Recipe-source audit in oracle-vectors/quest-content.json: 11 source quests, 7 contracts (Q1007-Q1013), 123 distinct referenced item ids, 62 missing from the item catalog; all 7 contract source quests are affected (D7-G11, issue 318). Evidence: `verification/c4/oracle-vectors/quest-content.json`
- Gap status: `open` - L2Solo extension on C4 recipe data; pure recipe_contract.rs has no registry consumer and no catalog-to-contract builder; 62/123 recipe-source item refs are missing and Q1007-Q1013 are unregistered (issues 318/327).
- Issue: [#327](https://github.com/TON14/L2Solo/issues/327)
- Cross domains: D2
- Plan: Decide custom-quest scope; add catalog loader/pool builder and missing item/recipe closure; register Q1007-Q1013 after scripted/mid adapter; add pool/claim/abandon/capacity and Q1012->Q1013 chain tests (issue 327).

##### `quest.third_profession_routes` - Third-profession route table and Q1001 finish checks

- Rule mapping: registry rule `quest.third_profession_routes`
- Area: Quest rewards and representative quest invariants
- In scope: yes
- Formula: 31 third-class routes map each parent second class to one third class with assignment stages (target NPCs/counts) and class names; for_parent_class/by_third_class lookups are bijective for the 31 C4 third classes; Q1001 Third Profession Field Trial is eligible at level >= 76 for a parent class with a route; offer/start/report/finish/confirm_abandon/abandon/refresh events; finish readiness requires the target class to match and exact equality cond == final_stage (number of stages) and kills == final_stage.count on the last stage (both over- and under-shoot are not ready); ready_to_finish_for_target handles non-standard assignments; Q1001 onKill tracks kills and kill NPCs derive from routes.
- Model: No Lean model: route table and finish-readiness states are pinned by oracle-vectors/quest-content.json (31 routes; ready/wrong-target/count-short/count-over/cond-short/cond-over/nonstandard cases) and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-quest-core quest definitions/engines and l2-server quest reward paths; row owner: cov-d67
- Public citations: `l2solo-js-third-prof-trial`, `l2solo-rust-quest-second-prof`, `l2solo-data-npcs-tree`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/quest-content.json`
- Rust implementation: pureCore: `crates/l2-quest-core/src/third_profession.rs::for_parent_class`, `crates/l2-quest-core/src/third_profession.rs::by_third_class`, `crates/l2-quest-core/src/third_profession.rs::ready_to_finish`; runtime: `crates/l2-server/src/game_server/admin.rs::handle_bypass_change_class`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Quest/ThirdProfessionTrial.js`, `src/GameServer/Quest/quests/Q1001_ThirdProfessionTrial.js`; symbols `forClass`, `killNpcs`, `readyToFinish`
- Data audit: Route audit in oracle-vectors/quest-content.json: 31 assignments and 31 routes, bijective mapping, min level 76, quest id 1001; admin class transfer already uses routes (D7 discovery). Evidence: `verification/c4/oracle-vectors/quest-content.json`
- Gap status: `partial` - Routes/tables are data-verified and used by admin transfer, class-template expansion and bots, but Q1001 is unregistered and no public C4 route data audit has been completed (issue 327). Finish vectors use exact cond == final_stage and kills == final-stage count (not >=).
- Issue: [#327](https://github.com/TON14/L2Solo/issues/327)
- Cross domains: D1
- Plan: Audit the 31 route rows against public C4 class-tree data; register Q1001 with a third-prof adapter; keep admin level-only bypass behavior recorded; add finish/ready vectors.

##### `npc.template_precedence` - NPC template first-match precedence and overlay order

- Rule mapping: registry rule `npc.template_precedence`
- Area: NPC skills, spawns and templates
- In scope: yes
- Formula: NPC templates are first-match-wins over the pre-cutover load order: gift files, quest-NPC overlay, npcs.json excluding id 135 and legacy IDs, legacy monsters, summons, 50+ zone files, c4_mobius_monsters, clan_halls, dynamic service NPCs (late-town 4, ziggurat 28, Giran Mammon 8126, Crystallization Station 90001, Giants Cave Surveyor 90002), Grand Boss overlay (12 rows replace/append), epic-drop/item overlay, raid-entity balance scale. Data-file first-match order matches pre-cutover: 3,750 unique data ids, 0 winner diffs, 0 missing ids; native adds 32 synthetic = 3,782 vs 3,785 pre-cutover (missing 8126/90001/90002).
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server data_loader NpcTemplate/skill/spawn loading and data/Npcs content; row owner: cov-d67
- Public citations: `l2solo-js-datacache`, `l2solo-js-npcs-data`, `l2solo-js-quest-npcs-data`, `l2solo-js-npc-data`, `l2solo-js-legacy-npc-data`, `l2solo-js-c4-late-town-gatekeepers`, `l2solo-js-giran-mammon`, `l2solo-js-crystal-station`, `l2solo-js-giants-surveyor`, `l2solo-js-grand-boss-rules`, `l2solo-rust-data-loader`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/npc-content-audit.json`
- Rust implementation: runtime: `crates/l2-server/src/data_loader.rs::load_npc_templates`, `crates/l2-server/src/data_loader.rs::append_synthetic_gatekeeper_templates`, `crates/l2-server/src/data_loader.rs::apply_grand_boss_npc_overlay`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/DataCache.js`; symbols `npcs`, `applyNpcAiTypes`, `weakenTemplates`
- Data audit: Precedence/template audit in oracle-vectors/npc-content-audit.json: 3,750 unique data ids, 32 synthetic templates, 3,782 native vs 3,785 pre-cutover, 0 winner differences, missing 8126/90001/90002; excluded non-runtime source files c4_*shops and c4_goddard_rune_source match pre-cutover. Evidence: `verification/c4/oracle-vectors/npc-content-audit.json`
- Gap status: `partial` - Data-file precedence matches; Grand Boss overlay is wired separately (npc.grand_boss_overlay), while raid balance, AI types and the three service NPC overlays are missing (issues 328/335/351).
- Issue: [#351](https://github.com/TON14/L2Solo/issues/351)
- Cross domains: D4, D8
- Plan: Add a precedence closure test/audit (unique ids, overlap winners, excluded files); load dynamic service NPCs; apply Grand Boss overlay before any balance policy; record exclusions explicitly (issue 351).

##### `npc.raid_entity_balance` - Pre-cutover RaidBossBalance 0.75 policy for raid entities

- Rule mapping: registry rule `npc.raid_entity_balance`
- Area: NPC skills, spawns and templates
- In scope: yes
- Formula: If parity is chosen, every loaded template with template.raidBoss === true or whose selfId is a raid-boss minion id scales pAtk/mAtk/pDef/mDef/maxHp/revHp by max(1, round(value * 0.75)); untouched fields/absent/non-positive values; maxMp/speed/atkSpd/exp/sp unchanged. 179 raidBoss rows + 408 distinct minion ids from Minions/*.json (keyed by minionId, not selfId/npcId) and 9 grand-boss minions; 407 minion ids resolve to loaded templates (one orphan minion id has no template and is excluded) and none overlap raidBoss rows, so 179 + 407 = 586 affected templates; example 10001 Greyclaw Kutus raw 61/857/6/348/23712/117.62 becomes 46/643/5/261/17784/88. This is an L2Solo balance policy, not C4; if C4 accuracy is chosen the raw data is canonical and the 0.75 factor is a recorded intentional divergence.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server data_loader NpcTemplate/skill/spawn loading and data/Npcs content; row owner: cov-d67
- Public citations: `l2solo-js-raid-boss-balance`, `l2solo-js-datacache`, `l2solo-js-raid-bosses-data`, `l2solo-js-grand-boss-rules`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/npc-content-audit.json`
- Rust implementation: runtime: `crates/l2-server/src/data_loader.rs::load_npc_templates`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/RaidBoss/RaidBossBalance.js`, `src/GameServer/DataCache.js`; symbols `RAID_ENTITY_SCALE`, `weakenTemplates`, `isRaidEntityTemplate`
- Data audit: Affected-id audit in oracle-vectors/npc-content-audit.json: 179 raidBoss rows + 408 distinct minion ids (keyed by minionId in data/Npcs/Minions/c4_raid_bosses.json 284 rows, c4_group_leaders.json 118 rows and 9 grand-boss minions); 407 resolve to loaded NPC templates and one orphan is excluded; 179 + 407 = 586 affected templates. Raw/weakened values for 10001 and negative controls; policy decision pending in issue 335. Evidence: `verification/c4/oracle-vectors/npc-content-audit.json`
- Gap status: `open` - No RaidBossBalance path exists natively; live raid encounters are ~33% stronger than pre-cutover JS; policy decision (port 0.75 or record divergence) is open (issue 335); apply after Grand Boss overlay if ported. Minion rows were originally keyed by selfId/npcId (0 ids); corrected to minionId, with 407 resolving to loaded templates and one orphan excluded (586 affected).
- Issue: [#335](https://github.com/TON14/L2Solo/issues/335)
- Cross domains: D1, D4
- Plan: Decide port-vs-divergence (issue 335); if porting, add a pure helper + tests applied after Grand Boss overlay; keep the affected-id audit and negative controls.

##### `npc.strong_type_max_hp_mul` - Strong Type maxHpMul data extraction and multiplier table

- Rule mapping: registry rule `npc.strong_type_max_hp_mul`
- Area: NPC skills, spawns and templates
- In scope: yes
- Formula: Permanent Strong Type maxHpMul = product of passive maxHpMul stats of all NPC skill bindings: skills 4303=2, 4304=3, 4305=4, 4306=5, 4307=6, 4310=9, 4311=0.5; 4302 race_fairy has no maxHpMul; resolved from data/Npcs/Skills/*.json (array or rows shapes) plus data/Pets/c4-quest-npcs.json skills, deduped by (npcId, skillId, level); invalid/non-positive/unsupported skills skipped; value multiplies hot kill EXP/SP before level-gap (D1 #434) and combat max HP via D3 npc.strong_type_max_hp (#316).
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server data_loader NpcTemplate/skill/spawn loading and data/Npcs content; row owner: cov-d67
- Public citations: `l2solo-js-npc-skills`, `l2solo-js-npc-skills-data`, `l2solo-js-strong-type-legacy-skills-data`, `l2solo-js-strong-type-half-skills-data`, `l2solo-js-quest-npcs-data`, `l2solo-js-raid-bosses-data`, `l2solo-rust-data-loader`, `l2solo-js-npc`, `l2solo-js-mob-experience`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/npc-content-audit.json`
- Rust implementation: runtime: `crates/l2-server/src/data_loader.rs::load_npc_strong_type_max_hp_muls`, `crates/l2-server/src/data_loader.rs::apply_npc_strong_type_max_hp_muls`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Npc/NpcSkills.js`, `src/GameServer/Npc/Npc.js`; symbols `maxHpMultiplierFor`, `templateMaxHpMultiplierFor`, `fetchRewardMaxHpMultiplier`
- Data audit: Strong Type audit in oracle-vectors/npc-content-audit.json + npc-strong-type-hp.json: 588 unique NPCs/bindings, 7 skills (4303/4304/4305/4306/4307/4310/4311), 0 NPCs with multiple Strong Type bindings, 4302 produces no scale, samples 794/798/919/920/921/5189/5198; quest-NPC rows included. Runtime reward scaling fixed in PR #434 and combat max HP fixed in #316 (D3 npc.strong_type_max_hp). Evidence: `verification/c4/oracle-vectors/npc-content-audit.json`, `verification/c4/oracle-vectors/npc-strong-type-hp.json`
- Gap status: `closed` - Data extraction is complete and verified; reward scaling (D1 exp.strong_type_reward) and hot combat max HP (D3 npc.strong_type_max_hp, issue 316 closed) are wired in stacked slices. No remaining data gap for the Strong Type subset.
- Issue: none
- Cross domains: D1, D3
- Plan: Keep data vectors; no runtime work remains for the Strong Type subset; cross-link D1/D3 rules and re-audit if NPC skill data changes.

##### `npc.skill_binding_integrity` - NPC skill binding validity, duplicates and template closure

- Rule mapping: registry rule `npc.skill_binding_integrity`
- Area: NPC skills, spawns and templates
- In scope: yes
- Formula: NPC skill bindings are valid when npcId/skillId/level are finite positive values; bindings resolve to an NPC template (except documented pet-only ids 12526/12527) and a skill template in the merged catalogue; pre-cutover dedupes/overrides: skills.json rows for legacy and phantom ids are excluded, then c4_legacy_monsters.json and c4_phantom_summons.json rows are appended; pet/quest/special rows are added; duplicate triples must not multiply damage/EXP. Audit: 74 files, 9,781 rows, 2,367 NPCs, 513 skill ids, 465 distinct templates, 467 duplicate triples, 48 bound skill ids absent from NPC templates (all resolve in player skill catalogs), 2 pet-only NPC ids.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server data_loader NpcTemplate/skill/spawn loading and data/Npcs content; row owner: cov-d67
- Public citations: `l2solo-js-npc-skills`, `l2solo-js-npc-skills-data`, `l2solo-js-quest-npcs-data`, `l2solo-js-legacy-npc-data`, `l2solo-data-npcs-tree`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/npc-content-audit.json`
- Rust implementation: runtime: `crates/l2-server/src/data_loader.rs::load_npc_strong_type_max_hp_muls`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Npc/NpcSkills.js`; symbols `prepareThreats`, `bindings`
- Data audit: Binding audit in oracle-vectors/npc-content-audit.json: 74 files, 9,781 rows, 9,314 distinct triples, 467 duplicate triples, 2,367 NPCs, 513 skill ids, 48 NPC-template-less skill ids, 2 pet-only NPC ids (12526/12527). Evidence: `verification/c4/oracle-vectors/npc-content-audit.json`
- Gap status: `partial` - Native loads only the Strong Type subset; a full NPC skill catalogue with legacy/phantom filtering and special pet/summon/grand-boss rows is absent; duplicate handling would diverge if a loader is added without the filters (D7-G12, issues 191/192/351).
- Issue: [#351](https://github.com/TON14/L2Solo/issues/351)
- Cross domains: D3
- Plan: Add a read-only audit for counts/duplicates/missing refs; implement the NPC skill catalogue loader only with skill execution (D3b) and include pre-cutover filtering/ordering and special pet/summon/grand-boss rows (issue 351).

##### `npc.skill_catalogue_composition` - NPC skill catalogue source composition and threat/combat filtering

- Rule mapping: registry rule `npc.skill_catalogue_composition`
- Area: NPC skills, spawns and templates
- In scope: yes
- Formula: Pre-cutover NPC skill catalogue composition: data/Skills/Active/active.json + data/Skills/Passive/passive.json + data/Npcs/Skills/active.json + c4_legacy_monster_templates.json + 21 zone *_templates.json + summon-action skills (4137/4139/4230/4378) + data/Pets/c4-skills.json + c4-quest-npcs.json skills + c4_phantom_summons.json templates + c4_grand_bosses.json skillTemplates; bindings from guard skills, quest-NPC skills, skills.json (legacy/phantom filtered), phantom rows, legacy rows, 40+ zone files and epic skillRows; threat membership is prepared for every loaded NPC; combat skills filter passive/notUsedInC4/skill type/target/distance (aura exception); pet special rows get pet-level-scaled levels.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server data_loader NpcTemplate/skill/spawn loading and data/Npcs content; row owner: cov-d67
- Public citations: `l2solo-js-npc-skills`, `l2solo-js-npc-skills-data`, `l2solo-js-quest-npcs-data`, `l2solo-js-grand-boss-rules`, `l2solo-js-raid-bosses-data`, `l2solo-js-npc`, `l2solo-js-active-skills-data`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/npc-content-audit.json`
- Rust implementation: runtime: `crates/l2-server/src/data_loader.rs::load_npc_strong_type_max_hp_muls`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Npc/NpcSkills.js`, `src/GameServer/Npc/Npc.js`; symbols `prepareThreats`, `threatSkills`, `specialPetRows`
- Data audit: Composition audit in oracle-vectors/npc-content-audit.json: pre-cutover selected catalogue has 465 distinct skill templates and 513 skill ids; 48 bound skill ids resolve only in player skill catalogs; native loads only the Strong Type subset (7 skills/588 rows). Evidence: `verification/c4/oracle-vectors/npc-content-audit.json`
- Gap status: `partial` - NPC active skill execution and the full merged catalogue are absent natively (D3b-12/D4-G4; issues 191/192/351); threat membership/combat filters are unported.
- Issue: [#351](https://github.com/TON14/L2Solo/issues/351)
- Cross domains: D3, D4
- Plan: Keep as data-verified until skill execution lands; add an NPC skill catalogue audit (rows/templates/sources) and threat-membership expected vectors; cross-link D3b skill.npc_skill_execution and D4 npc.ai.combat_skill_choice (issue 351).

##### `npc.ai_type_assignment` - NPC AI type map coverage and explicit-vs-derived policy

- Rule mapping: registry rule `npc.ai_type_assignment`
- Area: NPC skills, spawns and templates
- In scope: yes
- Formula: data/Npcs/ai.json maps 5,863 NPC ids to explicit AI types (FIGHTER=0, MAGE=1, BALANCED=2, ARCHER=3, CORPSE special); when a loaded NPC row lacks template.ai, pre-cutover fills it from ai.json before threat preparation/combat choice. Native NpcTemplate has no ai field and never reads ai.json; cold mob_action derives AI from skills/attack radius with explicit AI none. Either load the explicit map or record the implicit derivation as canonical; neither may silently disagree on MAGE/ARCHER/BALANCED for covered rows.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server data_loader NpcTemplate/skill/spawn loading and data/Npcs content; row owner: cov-d67
- Public citations: `l2solo-js-ai-data`, `l2solo-js-datacache`, `l2solo-js-npc-skills`, `l2solo-js-npc-data`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/npc-content-audit.json`
- Rust implementation: runtime: `crates/l2-server/src/data_loader.rs::parse_npc_template`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/DataCache.js`, `data/Npcs/ai.json`; symbols `applyNpcAiTypes`
- Data audit: AI census in oracle-vectors/npc-content-audit.json: 5,863 entries (FIGHTER 4,169; BALANCED 1,337; ARCHER 253; MAGE 103; CORPSE 1); 0 loaded data rows carry template.ai; ai.json covers 3,421 of 3,742 unique rows (321 uncovered). Evidence: `verification/c4/oracle-vectors/npc-content-audit.json`
- Gap status: `open` - Native ignores ai.json; no AI-type vector before this pass; latent while hot NPCs do not choose skills (D4-G4/D3b-12; issue 351).
- Issue: [#351](https://github.com/TON14/L2Solo/issues/351)
- Cross domains: D3, D4
- Plan: Decide explicit-vs-derived AI; if explicit, add ai to NpcTemplate and load ai.json with an overlay test; if derived, record the policy and provenance; do not claim both as C4 authority (issue 351).

##### `npc.quest_npc_availability` - Quest-NPC template/spawn availability and disabled-reason closure

- Rule mapping: registry rule `npc.quest_npc_availability`
- Area: NPC skills, spawns and templates
- In scope: yes
- Formula: Every NPC referenced by an active quest talk/kill/event/drop/take/reward path must have a loaded template and (for static quest NPCs) a world spawn; quest-exclusive dynamic spawns are exempt but listed as quest_spawns; disabled quest reasons must be justified by missing templates/spawns at the current data revision. Audit: all 153 distinct NPC ids referenced by the 41 live declarative quests have templates and spawns; 7989 (Q340 chest) has a template but no static spawn; of 16 disabled scripted quests Q35/Q38/Q39 now have all required NPCs/spawns and Q32 still lacks 8706 (135 now spawned); 13 others still lack at least one required NPC.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server data_loader NpcTemplate/skill/spawn loading and data/Npcs content; row owner: cov-d67
- Public citations: `l2solo-js-quest-registry`, `l2solo-js-spawn-npcs`, `l2solo-rust-data-loader`, `l2solo-js-npcs-data`, `l2solo-js-quest-npcs-data`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/npc-content-audit.json`
- Rust implementation: runtime: `crates/l2-server/src/data_loader.rs::load_npc_templates`, `crates/l2-server/src/data_loader.rs::load_npc_spawns`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Quest/QuestRegistry.js`, `src/GameServer/World/Generics/SpawnNpcs.js`; symbols `disabledReason`, `catalogueSpawns`
- Data audit: Availability audit in oracle-vectors/npc-content-audit.json: 153 live-quest NPC refs with 0 missing templates/spawns; 16 disabled reasons, stale Q35/Q38/Q39, partly stale Q32, 13 still missing required NPCs; 7989 quest-exclusive; 8706 absent from templates (issue 327). Evidence: `verification/c4/oracle-vectors/npc-content-audit.json`
- Gap status: `partial` - Disabled metadata is stale for Q35/Q38/Q39 and partly Q32; quest-exclusive 7989 has no static spawn (dynamic spawn path absent, issue 327); no reachability closure test in CI (issue 215/288).
- Issue: [#327](https://github.com/TON14/L2Solo/issues/327)
- Cross domains: D4
- Plan: Add a generated closure audit (quest metadata -> templates/spawns) and a test; refresh disabled reasons and re-enable Q35/Q38/Q39 with the scripted adapter; ensure Q1012/Q1013 Mara 90002 is added (issue 351/327).

##### `npc.spawn_catalogue_integrity` - Static spawn catalogue counts, period data and template closure

- Rule mapping: registry rule `npc.spawn_catalogue_integrity`
- Area: NPC skills, spawns and templates
- In scope: yes
- Formula: Static spawn catalogue integrity across 10 data files: 3,337 areas, 10,320 definitions, 22,348 instances; every definition references a loaded NPC template (0 missing); totals non-zero with coordinates or polygon; period counts always 10,264, day 21, night 35; 3 definitions with respawn 0; synthetic gatekeepers add 4 late-town + 28 ziggurat definitions; c4_quest_content contributes 27 definitions; D4 owns runtime spawn/respawn/period behavior and territory Z.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server data_loader NpcTemplate/skill/spawn loading and data/Npcs content; row owner: cov-d67
- Public citations: `l2solo-js-spawn-npcs`, `l2solo-js-day-night`, `l2solo-data-npcs-tree`, `l2solo-rust-data-loader`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/npc-content-audit.json`
- Rust implementation: runtime: `crates/l2-server/src/data_loader.rs::load_npc_spawns`, `crates/l2-server/src/data_loader.rs::parse_spawn_areas`, `crates/l2-server/src/data_loader.rs::append_synthetic_gatekeeper_spawns`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/World/Generics/SpawnNpcs.js`, `src/GameServer/World/DayNightSpawnManager.js`; symbols `catalogueSpawns`, `changeMode`
- Data audit: Spawn census in oracle-vectors/npc-content-audit.json: 10 files, 3,337 areas, 10,320 definitions, 22,348 instances, 0 missing templates; synthetic 32; quest content 27; reference period/no-respawn counts recorded from the D7 audit (issue 215). Evidence: `verification/c4/oracle-vectors/npc-content-audit.json`
- Gap status: `partial` - Referential closure is clean on the content side; D4 owns spawn/respawn/period runtime and territory Z (D4-G5/G10); spawn count/ordinal data gaps remain in issue 215.
- Issue: [#215](https://github.com/TON14/L2Solo/issues/215)
- Cross domains: D4
- Plan: Add a spawn integrity audit/vector (done); coordinate D4 period/ordinal work and issue 215; preserve spawn ordinals when fixing counts.

##### `npc.quest_content_bindings` - Quest-content NPC, pet/quiz and recipe-catalog bindings

- Rule mapping: registry rule `npc.quest_content_bindings`
- Area: NPC skills, spawns and templates
- In scope: yes
- Formula: Quest content files are internally consistent: data/Npcs/c4_quest_content.json (28 NPC templates) and its spawn file (27 static definitions; 7989 is quest-spawn-only for Q340); data/Pets/c4-quest-npcs.json (8 NPCs, 20 skill rows, 8 reward rows, 1 empty spawn area, 39/39 reward item refs resolve); data/Pets/c4-wolf-quiz.json (14 questions, 3 tutorial entries) required by Q419; data/Recipes/c4_high_grade_recipe_quests.json (11 source quests, 7 contracts, 123 distinct item refs of which 62 are missing); quest-NPC Strong Type rows 919/920/921/5189 at 0.5.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server data_loader NpcTemplate/skill/spawn loading and data/Npcs content; row owner: cov-d67
- Public citations: `l2solo-data-quest-content`, `l2solo-data-quest-content-spawns`, `l2solo-js-quest-npcs-data`, `l2solo-data-wolf-quiz`, `l2solo-data-recipe-quests`, `l2solo-js-recipe-field-contracts`, `l2solo-js-spawn-npcs`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/npc-content-audit.json`
- Rust implementation: runtime: `crates/l2-server/src/data_loader.rs::load_npc_templates`, `crates/l2-server/src/data_loader.rs::load_npc_spawns`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Quest/MidQuest.js`, `src/GameServer/Items/RecipeFieldContracts.js`; symbols `create`, `contracts`
- Data audit: Quest-content audit in oracle-vectors/npc-content-audit.json: 28 templates, 27 spawns, 7989 no static spawn, 8 quest NPCs / 20 skills / 8 rewards, 14 quiz questions / 3 tutorials, 11 recipe source quests / 123 refs / 62 missing (upstream issue 318). Evidence: `verification/c4/oracle-vectors/npc-content-audit.json`
- Gap status: `partial` - Wolf-quiz and recipe-catalog loaders are absent; 7989 dynamic spawn is absent; 62/123 recipe-source item refs are missing; Q635/other mid quests are unregistered (issues 318/327).
- Issue: [#318](https://github.com/TON14/L2Solo/issues/318)
- Cross domains: D2
- Plan: Add content-binding audit tests; load wolf quiz + recipe catalog in the relevant adapters; add 7989 dynamic-spawn test; resolve missing item/recipe refs with D2 (issues 318/327).

##### `npc.dynamic_service_npcs` - Pre-cutover service NPC overlays missing from native data

- Rule mapping: registry rule `npc.dynamic_service_npcs`
- Area: NPC skills, spawns and templates
- In scope: yes
- Formula: Pre-cutover DataCache appends service NPC templates/spawns not present in data files: 4 late-town gatekeepers (8275, 8320, 8256, 8300), 28 Seven Signs ziggurat gatekeepers (8095-8125 odd/even pairs), Giran Mammon 8126 (Blacksmith of Mammon, free unsealing when Seven Signs disabled; also used as traveling smith), Crystallization Station 90001 (custom service fee 15%, displays 8126), Giants Cave Surveyor Mara 90002 (Q1012/Q1013 contract NPC, model from 8833). Native synthesizes only 4+28, so 8126/90001/90002 are absent (3,782 vs 3,785 templates).
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server data_loader NpcTemplate/skill/spawn loading and data/Npcs content; row owner: cov-d67
- Public citations: `l2solo-js-giran-mammon`, `l2solo-js-crystal-station`, `l2solo-js-giants-surveyor`, `l2solo-js-c4-late-town-gatekeepers`, `l2solo-js-seven-signs-dungeon-teleports`, `l2solo-rust-data-loader`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/npc-content-audit.json`
- Rust implementation: runtime: `crates/l2-server/src/data_loader.rs::append_synthetic_gatekeeper_templates`, `crates/l2-server/src/data_loader.rs::append_synthetic_gatekeeper_spawns`, `crates/l2-server/src/data_loader.rs::load_seven_signs_npcs`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/World/GiranMammon.js`, `src/GameServer/World/GiranCrystallizationStation.js`, `src/GameServer/World/GiantsCaveSurveyor.js`; symbols `npcId`, `npcs`, `spawns`, `template`
- Data audit: Service overlay audit in oracle-vectors/npc-content-audit.json: 8126/90001/90002 absent from data/Npcs (3,782 native vs 3,785 pre-cutover); late-town 4 and ziggurat 28 synthetic present; 8688/8690 (Olympiad) present; 8126/90001/90002 flagged for issue 351. Evidence: `verification/c4/oracle-vectors/npc-content-audit.json`
- Gap status: `open` - 8126/90001/90002 are not present in all data files or native code; native Seven Signs loader deliberately excludes Mammon/marketeers; custom 90001/90002 are L2Solo extensions that need an explicit scope decision (issue 351).
- Issue: [#351](https://github.com/TON14/L2Solo/issues/351)
- Cross domains: D4, D6
- Plan: Add 8126/90001/90002 templates+spawns (or explicitly descope the custom 90001/90002 and record Mammon as D6 event); add tests; decide whether Mammon 8126 is static or event-gated (issue 351).

##### `content.cross_reference_integrity` - Cross-reference integrity audit for quest and NPC content

- Rule mapping: registry rule `content.cross_reference_integrity`
- Area: Data/content audits
- In scope: yes
- Formula: A generated audit verifies every content reference checkable without runtime: quest metadata NPCs -> templates/spawns (153/153 live refs); quest-authored/runtime item IDs -> item catalog; NPC skill bindings -> NPC templates/skills/levels (48 NPC-template-less ids globally resolved, 2 pet-only); NPC reward items -> item catalog (39/39); spawn definitions -> NPC templates (10,320/10,320); quest content catalogs -> templates/spawns; recipe contract source items/pools -> recipe/item catalog (62/123 missing); disabled-reason mismatches (Q32/Q35/Q38/Q39) are listed.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: verification/c4 data-audit and content audit artifacts; row owner: cov-d67
- Public citations: `l2solo-data-recipes-csv`, `l2solo-data-items-tree`, `l2solo-data-npcs-tree`, `l2solo-js-datacache`, `l2solo-js-npc-skills`, `l2solo-js-recipe-field-contracts`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/content-audit.json`
- Rust implementation: runtime: `crates/l2-server/src/data_loader.rs::load_from_dir`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/DataCache.js`, `src/GameServer/Item/ItemTemplateIndex.js`, `src/GameServer/Knowledge/GameDataCatalogue.js`, `src/GameServer/Knowledge/SpawnCatalog.js`; symbols `items`, `npcs`, `find`
- Data audit: Cross-reference audit in oracle-vectors/content-audit.json: live quest NPC refs 153/153; spawn defs 10,320/10,320; Strong Type 588/588; quest-NPC reward refs 39/39; recipe source refs 62/123 missing (ids listed); 48 NPC-template-less skill ids; 2 pet-only NPC ids; disabled reason mismatches 32/35/38/39. Evidence: `verification/c4/oracle-vectors/content-audit.json`
- Gap status: `partial` - No global closure test in CI; 62/123 recipe-source item refs missing (issue 318) and disabled-reason mismatches (issue 327) are the actionable failures; D2 owns the item/recipe catalog and D4 owns spawn/runtime (issue 288).
- Issue: [#288](https://github.com/TON14/L2Solo/issues/288)
- Cross domains: D2, D4, D8
- Plan: Promote the generated audit to a reproducible read-only script/vector (done) and group remaining failures by owner (D2/D4/D7); add a CI-facing audit test without modifying data; open/keep issues only after repro (issues 288/318/327).

##### `content.hash_manifest` - Content data hash manifest and public provenance anchors

- Rule mapping: registry rule `content.hash_manifest`
- Area: Data/content audits
- In scope: yes
- Formula: Content data files used by D6/D7 rules carry public provenance and SHA-256 anchors in citations.json/registry where authoritative (for example c4_grand_bosses.json records its Lisvus revision and per-source hashes; quest/NPC/spawn/seven-signs/castle/clan-hall/extractable/diamond/recipe data files are pinned in citations.json to the public data snapshot with per-file SHA-256). The manifest distinguishes public C4 reference anchors from L2Solo data-derived parity references (not C4 authority).
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: verification/c4 data-audit and content audit artifacts; row owner: cov-d67
- Public citations: `l2solo-data-castle-services`, `l2solo-data-seven-signs`, `l2solo-data-clan-halls-catalog`, `l2solo-data-clan-halls-doors`, `l2solo-data-clan-halls-support`, `l2solo-data-dimensional-diamonds`, `l2solo-data-extractable-items`, `l2solo-data-quest-content`, `l2solo-data-quest-content-spawns`, `l2solo-data-wolf-quiz`, `l2solo-data-recipe-quests`, `l2solo-js-ai-data`, `l2solo-data-grand-bosses`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/content-audit.json`
- Rust implementation: none
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `data/RaidBoss/c4_grand_bosses.json`, `data/World/c4_seven_signs.json`; symbols `sourceHashes`, `source`
- Data audit: Hash manifest in oracle-vectors/content-audit.json covers 13 key content files with current SHA-256 values and the data snapshot commit 669313fbd; citations.json records the same SHA-256 anchors (including the Grand Boss sourceHashes for Lisvus fdc7e33a). Evidence: `verification/c4/oracle-vectors/content-audit.json`
- Gap status: `closed` - Provenance metadata is now consistent for the D6/D7-audited files; D2/D4/D8 still own adjacent data manifests and the public C4 per-quest script hash anchors (not re-fetched during the coverage pass due to GitLab rate limiting).
- Issue: none
- Cross domains: D2, D8
- Plan: Extend the manifest when new data files become authoritative; keep citations.json contentSha256 values in sync with data changes; record public script URLs with hashes when network access allows.

##### `content.audit_coverage` - D7 audit coverage metrics and unchecked-item ledger

- Rule mapping: registry rule `content.audit_coverage`
- Area: Data/content audits
- In scope: yes
- Formula: D7 coverage metrics record what was audited, how (numeric/value-level diff vs structural-only), reference divergence records and remaining unchecked items, so structural validation is not reported as full audit. At this baseline: 41 live declarative quests runtime-covered of 164 active (123 unchecked at runtime); 588 Strong Type bindings value-audited; 4,614 spawned/template rows count-audited; 10,320 spawn defs referential audit; 9,781 skill bindings count/duplicate/template audit; 7 representative reward rows compared across public references; 11 recipe-source quests item-audited; 16 disabled reasons audited; Grand Boss (12) numerically diffed, raid balance affected ids audited (586 = 179 raidBoss + 407 resolved minion ids of 408; sample 10001 raw/weakened and negative controls, not all 586 value-diffed) and missing service NPCs (3) row-presence audited; 0 per-quest scripts modelled in Lean.
- Model: No Lean model: behaviour and/or data invariants are pinned by oracle vectors and data audits.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: verification/c4 data-audit and content audit artifacts; row owner: cov-d67
- Public citations: `l2solo-js-quest-registry`, `l2solo-rust-data-loader`, `l2solo-data-recipe-quests`, `l2solo-js-quest-service`, `l2solo-js-npc-skills`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/content-audit.json`
- Rust implementation: none
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Quest/QuestRegistry.js`, `src/GameServer/DataCache.js`; symbols `entries`, `npcs`
- Data audit: Coverage metrics in oracle-vectors/content-audit.json: 41/164 live quests covered, 123 unchecked; 588 Strong Type; 4,614 spawned/template rows; 10,320 spawn defs; 9,781 skill bindings; 7 reward rows; 11 recipe quests; 16 disabled reasons; unchecked ledger lists full per-quest rewards, full 3,750 NPC audit, full item/recipe audit (D2) and per-quest public script comparison. Evidence: `verification/c4/oracle-vectors/content-audit.json`
- Gap status: `partial` - Unchecked ledger remains: full per-quest reward values for all 164 active quests, full 3,750 NPC row audit, full item/recipe catalog audit (D2), public C4 per-quest script comparison for every quest; issue 288 tracks Phase 2 regression matrix expansion.
- Issue: [#288](https://github.com/TON14/L2Solo/issues/288)
- Cross domains: D8
- Plan: Maintain the unchecked ledger in gap-report.md; expand representative/all-family reward and content audits; record unresolved reference ties (issue 335) and re-run the audit after each content wave (issue 288).

##### `D7.oos-full-quest-scripts` - Out-of-scope: full per-quest scripts and line-by-line Lean

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Out-of-scope: full per-quest scripts
- In scope: no - 180 defined / 164 active quests are content-defined handlers; proving each script line-by-line in Lean is high-churn and low-ROI, and l2-quest-core is not an Aeneas extraction target. D7 models generic engines, representative invariants and data audits.
- Formula: Out of scope: 180 defined / 164 active quests are content-defined handlers; proving each script line-by-line in Lean is high-churn and low-ROI, and l2-quest-core is not an Aeneas extraction target. D7 models generic engines, representative invariants and data audits.
- Model: No Lean model; out-of-scope boundary.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server platform/bot or content scripts; row owner: cov-d67
- Public citations: none - Out-of-scope boundary; no C4 rule evidence is claimed.
- Lean: status `not-applicable`
- Refinement: status `not-applicable`
- Oracle vectors: none - Out-of-scope boundary; no per-rule vectors.
- Rust implementation: Out-of-scope: see reason.
- JS reference: Out-of-scope: see reason.
- Data audit: Out-of-scope boundary.
- Gap status: `not-applicable`
- Issue: none
- Plan: Keep per-quest content as data audits + representative vectors and reference-divergence records; model generic engines/state invariants in C4Spec.QuestRuntime and cross-link D1 reward rules.


### D8 - Data & cross-cutting

Goal scope: C4 tables/schemas, authority/reference divergences, f64 mathematical models, RNG-bound/roll semantics, citations/privacy, coverage/metrics. Out-of-scope implementation/platform boundaries are also recorded here with justification.

#### Area inventory

| Area | Rows |
| --- | --- |
| C4 tables and schemas | `data.c4_table_schema` |
| Authority order and reference divergences | `D8.authority-divergences` |
| f64 mathematical models and rounding semantics | `math.f64_rounding` |
| RNG bounds and roll semantics | `rng.roll_semantics` |
| Citations, privacy and forbidden-token hygiene | `D8.citations-privacy-hygiene` |
| Coverage matrix, metrics and registry schema | `D8.coverage-matrix-metrics` |
| Out-of-scope: network protocols and packet bytes | `D8.oos-network-protocols` |
| Out-of-scope: SQLite and persistence implementation | `D8.oos-sqlite-persistence` |
| Out-of-scope: event loop, timers and scheduler | `D8.oos-event-loop` |
| Out-of-scope: UI, HTML and localization | `D8.oos-ui-localization` |
| Out-of-scope: anticheat and security | `D8.oos-anticheat-security` |
| Out-of-scope: performance as such | `D8.oos-performance` |

#### Rows

| Row | Rule ID | Area | Classification | In scope | Lean | Refinement | Vectors | Gap | Owner | Issue |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `D8.authority-divergences` | - | Authority order and reference divergences | data-verified | yes | not-applicable | not-applicable | - | partial | cov-d1d8 | [#335](https://github.com/TON14/L2Solo/issues/335) |
| `D8.citations-privacy-hygiene` | - | Citations, privacy and forbidden-token hygiene | data-verified | yes | not-applicable | not-applicable | - | closed | cov-d1d8 | - |
| `D8.coverage-matrix-metrics` | - | Coverage matrix, metrics and registry schema | data-verified | yes | not-applicable | not-applicable | - | closed | cov-d1d8 | - |
| `D8.oos-network-protocols` | - | Out-of-scope: network protocols and packet bytes | out-of-scope | no | not-applicable | not-applicable | - | not-applicable | lead | - |
| `D8.oos-sqlite-persistence` | - | Out-of-scope: SQLite and persistence implementation | out-of-scope | no | not-applicable | not-applicable | - | not-applicable | lead | - |
| `D8.oos-event-loop` | - | Out-of-scope: event loop, timers and scheduler | out-of-scope | no | not-applicable | not-applicable | - | not-applicable | lead | - |
| `D8.oos-ui-localization` | - | Out-of-scope: UI, HTML and localization | out-of-scope | no | not-applicable | not-applicable | - | not-applicable | lead | - |
| `D8.oos-anticheat-security` | - | Out-of-scope: anticheat and security | out-of-scope | no | not-applicable | not-applicable | - | not-applicable | lead | - |
| `D8.oos-performance` | - | Out-of-scope: performance as such | out-of-scope | no | not-applicable | not-applicable | - | not-applicable | lead | - |
| `math.f64_rounding` | `math.f64_rounding` | f64 mathematical models and rounding semantics | tested-only | yes | proven | none | 1 | partial | cov-d1d8 | [#287](https://github.com/TON14/L2Solo/issues/287) |
| `rng.roll_semantics` | `rng.roll_semantics` | RNG bounds and roll semantics | tested-only | yes | proven | none | 1 | closed | cov-d1d8 | - |
| `data.c4_table_schema` | `data.c4_table_schema` | C4 tables and schemas | data-verified | yes | not-modeled | none | 1 | partial | cov-d1d8 | [#288](https://github.com/TON14/L2Solo/issues/288) |

#### Row details

##### `D8.authority-divergences` - Authority order and reference divergences catalog

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Authority order and reference divergences
- In scope: yes
- Formula: Not a numeric formula: structured catalog of per-rule canonical choices, emulator disagreements and the 12-entry open/decided cross-cutting decision register generated from rule-registry.json.
- Model: Structured reference-divergence catalog + decision register; authority order from README/registry; each entry links its rule, canonical oracle vectors and citations.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: lead (C4 reference authority review); row owner: cov-d1d8
- Public citations: `l2solo-js-death-experience`, `lisvus-pc-death`, `l2solo-js-pvp-rules`, `l2solo-js-progression-rates`, `l2solo-js-party-math`, `lisvus-rates-properties`
- Lean: status `not-applicable`
- Refinement: status `not-applicable`
- Oracle vectors: none - Not applicable: divergence catalog over registry metadata and public references, not numeric oracle vectors.
- Rust implementation: Not applicable: reference-divergence catalog over public sources and registry metadata.
- JS reference: Not applicable: reference-divergence catalog over public sources; JS paths are recorded per rule row.
- Data audit: reference-divergences.json is generated/checked by gen-crosscutting-catalog.mjs from rule-registry knownDivergences plus the 12-entry decision register (264 entries across 117 rules); gap-report.md records emulator disagreements and public citations. Evidence: `verification/c4/reference-divergences.json`, `verification/c4/gen-crosscutting-catalog.mjs`, `verification/c4/gap-report.md`
- Gap status: `partial` - Catalog covers all rule knownDivergences and the 12-entry decision register. Open decisions are tracked in their owning issues: issue 335 (quest reward/RaidBossBalance canonical decisions; this row links the decision register), 342 (NPC-killer drop), 322/295 (pet/restart/mass-pet), 332 (PvP/flag), 287 (f64 model) and 292 (clan SP).
- Issue: [#335](https://github.com/TON14/L2Solo/issues/335)
- Cross domains: D1, D2, D3, D4, D6, D7
- Plan: Keep reference-divergences.json in sync when rule knownDivergences or the decision register change; resolve open decisions in the linked issues and update canonical choices here.

##### `D8.citations-privacy-hygiene` - Citations, privacy and forbidden-token hygiene

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Citations, privacy and forbidden-token hygiene
- In scope: yes
- Formula: Not a numeric formula: public https citations, hash anchors and forbidden-token hygiene
- Model: Process control: check-citations.py validates citation closure, public https URLs, hash metadata and scans verification/c4 for forbidden tokens; check-coverage.py scans matrix files with the same patterns.
- C4 authority: No C4 numeric authority; public-reference hygiene, coverage metrics and checking policy for the C4 reference model.
- Semantic owner: verification/c4 tooling (coverage/checkers); row owner: cov-d1d8
- Public citations: none - No C4 citation applies: this is a verification/process control; evidence is recorded in dataEvidence.
- Lean: status `not-applicable`
- Refinement: status `not-applicable`
- Oracle vectors: none - Not applicable: checker/process evidence, no oracle vectors.
- Rust implementation: Not applicable: verification tooling (Python checkers).
- JS reference: Not applicable: verification tooling.
- Data audit: Verified by verification/c4/check-citations.py --check (citation closure, public https URLs, hash metadata, forbidden-token scan across verification/c4 including reference-divergences.json, table-schema-inventory.json and gen-crosscutting-catalog.mjs) and verification/c4/check-coverage.py --check (forbidden-token scan of matrix files). Evidence: `verification/c4/check-citations.py`, `verification/c4/check-coverage.py`, `verification/c4/gen-crosscutting-catalog.mjs`
- Gap status: `closed` - Catalog, inventory and oracle vectors must pass the public-citation/forbidden-token checks; verified closed on this branch.
- Issue: none

##### `D8.coverage-matrix-metrics` - Coverage matrix, metrics and registry schema

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Coverage matrix, metrics and registry schema
- In scope: yes
- Formula: Not a numeric formula: row/domain/status counts and closure checks
- Model: Process control: check-coverage.py validates 0 unmapped rows, 8 domains, registry/matrix rule closure, status consistency, citation/vector/Lean closure and JSON/MD sync; metrics are rendered in coverage-matrix.md.
- C4 authority: No C4 numeric authority; public-reference hygiene, coverage metrics and checking policy for the C4 reference model.
- Semantic owner: verification/c4 tooling (coverage/checkers); row owner: cov-d1d8
- Public citations: none - No C4 citation applies: this is a verification/process control; evidence is recorded in dataEvidence.
- Lean: status `not-applicable`
- Refinement: status `not-applicable`
- Oracle vectors: none - Not applicable: checker/process evidence, no oracle vectors.
- Rust implementation: Not applicable: verification tooling (Python checkers).
- JS reference: Not applicable: verification tooling.
- Data audit: Verified by verification/c4/check-coverage.py --check: 258 rows (199 registry rules, 63 open-gap rows, 26 data-verified rows, 10 out-of-scope boundaries, 28 modeled-invariant rows), 8 domains, 0 unmapped, 194 rows cite 45 open issues (all open), registry/citation/vector/Lean closure, status consistency and MD sync; current counts are rendered in coverage-matrix.md and README.md. Evidence: `verification/c4/check-coverage.py`, `verification/c4/coverage-matrix.json`, `verification/c4/coverage-matrix.md`
- Gap status: `closed` - Coverage metrics and closure checks were refreshed after the stacked D2/D6/D7 and D1+D8 coverage-completion and review-fix passes; all 194 rows citing issues reference open issues (no closed issue links); see coverage-matrix.md and README.md for rendered counts.
- Issue: none

##### `D8.oos-network-protocols` - Network protocols and packet bytes

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Out-of-scope: network protocols and packet bytes
- In scope: no - Network protocols and packet bytes are implementation wire behavior, not C4 rule semantics; excluded from the C4 reference/Lean model (protocol parity may use separate tests).
- Formula: Not a C4 rule (out-of-scope boundary).
- Model: Not modelled: out-of-scope implementation/platform concern.
- C4 authority: No C4 authority claim - out-of-scope implementation/platform boundary.
- Semantic owner: Platform/runtime boundary (not a C4 rule); row owner: lead
- Public citations: none - Out of scope; no C4 citation applies. Justification is recorded in outOfScopeReason.
- Lean: status `not-applicable`
- Refinement: status `not-applicable`
- Oracle vectors: none - Not applicable: out-of-scope boundary, no oracle vectors.
- Rust implementation: Not applicable (out of scope).
- JS reference: Not applicable (out of scope).
- Data audit: Not applicable: out-of-scope boundary.
- Gap status: `not-applicable`
- Issue: none

##### `D8.oos-sqlite-persistence` - SQLite and persistence implementation

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Out-of-scope: SQLite and persistence implementation
- In scope: no - SQLite schema and persistence implementation are storage behavior, not a C4 rule; excluded from the C4 reference/Lean model (data-rule invariants remain in D2).
- Formula: Not a C4 rule (out-of-scope boundary).
- Model: Not modelled: out-of-scope implementation/platform concern.
- C4 authority: No C4 authority claim - out-of-scope implementation/platform boundary.
- Semantic owner: Platform/runtime boundary (not a C4 rule); row owner: lead
- Public citations: none - Out of scope; no C4 citation applies. Justification is recorded in outOfScopeReason.
- Lean: status `not-applicable`
- Refinement: status `not-applicable`
- Oracle vectors: none - Not applicable: out-of-scope boundary, no oracle vectors.
- Rust implementation: Not applicable (out of scope).
- JS reference: Not applicable (out of scope).
- Data audit: Not applicable: out-of-scope boundary.
- Gap status: `not-applicable`
- Issue: none

##### `D8.oos-event-loop` - Event loop, timers and scheduler

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Out-of-scope: event loop, timers and scheduler
- In scope: no - Event loop, timer and scheduler implementation is runtime architecture, not C4 rule semantics; excluded from the C4 reference/Lean model.
- Formula: Not a C4 rule (out-of-scope boundary).
- Model: Not modelled: out-of-scope implementation/platform concern.
- C4 authority: No C4 authority claim - out-of-scope implementation/platform boundary.
- Semantic owner: Platform/runtime boundary (not a C4 rule); row owner: lead
- Public citations: none - Out of scope; no C4 citation applies. Justification is recorded in outOfScopeReason.
- Lean: status `not-applicable`
- Refinement: status `not-applicable`
- Oracle vectors: none - Not applicable: out-of-scope boundary, no oracle vectors.
- Rust implementation: Not applicable (out of scope).
- JS reference: Not applicable (out of scope).
- Data audit: Not applicable: out-of-scope boundary.
- Gap status: `not-applicable`
- Issue: none

##### `D8.oos-ui-localization` - UI, HTML and localization

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Out-of-scope: UI, HTML and localization
- In scope: no - UI, HTML and localization behavior is presentation, not C4 rule semantics; excluded from the C4 reference/Lean model.
- Formula: Not a C4 rule (out-of-scope boundary).
- Model: Not modelled: out-of-scope implementation/platform concern.
- C4 authority: No C4 authority claim - out-of-scope implementation/platform boundary.
- Semantic owner: Platform/runtime boundary (not a C4 rule); row owner: lead
- Public citations: none - Out of scope; no C4 citation applies. Justification is recorded in outOfScopeReason.
- Lean: status `not-applicable`
- Refinement: status `not-applicable`
- Oracle vectors: none - Not applicable: out-of-scope boundary, no oracle vectors.
- Rust implementation: Not applicable (out of scope).
- JS reference: Not applicable (out of scope).
- Data audit: Not applicable: out-of-scope boundary.
- Gap status: `not-applicable`
- Issue: none

##### `D8.oos-anticheat-security` - Anticheat and security

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Out-of-scope: anticheat and security
- In scope: no - Anticheat and security enforcement are platform/policy behavior, not C4 rule semantics; excluded from the C4 reference/Lean model.
- Formula: Not a C4 rule (out-of-scope boundary).
- Model: Not modelled: out-of-scope implementation/platform concern.
- C4 authority: No C4 authority claim - out-of-scope implementation/platform boundary.
- Semantic owner: Platform/runtime boundary (not a C4 rule); row owner: lead
- Public citations: none - Out of scope; no C4 citation applies. Justification is recorded in outOfScopeReason.
- Lean: status `not-applicable`
- Refinement: status `not-applicable`
- Oracle vectors: none - Not applicable: out-of-scope boundary, no oracle vectors.
- Rust implementation: Not applicable (out of scope).
- JS reference: Not applicable (out of scope).
- Data audit: Not applicable: out-of-scope boundary.
- Gap status: `not-applicable`
- Issue: none

##### `D8.oos-performance` - Performance as such

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Out-of-scope: performance as such
- In scope: no - Performance engineering and benchmarks are non-functional concerns, not C4 rule semantics; excluded from the C4 reference/Lean model.
- Formula: Not a C4 rule (out-of-scope boundary).
- Model: Not modelled: out-of-scope implementation/platform concern.
- C4 authority: No C4 authority claim - out-of-scope implementation/platform boundary.
- Semantic owner: Platform/runtime boundary (not a C4 rule); row owner: lead
- Public citations: none - Out of scope; no C4 citation applies. Justification is recorded in outOfScopeReason.
- Lean: status `not-applicable`
- Refinement: status `not-applicable`
- Oracle vectors: none - Not applicable: out-of-scope boundary, no oracle vectors.
- Rust implementation: Not applicable (out of scope).
- JS reference: Not applicable (out of scope).
- Data audit: Not applicable: out-of-scope boundary.
- Gap status: `not-applicable`
- Issue: none

##### `math.f64_rounding` - ECMAScript Math.round/floor/ceil semantics used by C4 f64 rule models

- Rule mapping: registry rule `math.f64_rounding`
- Area: f64 mathematical models and rounding semantics
- In scope: yes
- Formula: jsRound(x) = floor(x + 1/2) (ties toward +infinity); jsFloor(x) = floor(x); jsCeil(x) = -floor(-x); roundHalfUp(x) = floor(x + 1/2)
- Model: C4Spec/Rounding.lean jsRound/jsFloor/jsCeil model: exact-rational half-tie direction, intCast/fractional/monotonic/bound proofs; Node Math.* vectors pin f64 values, -0 and NaN/+-Infinity.
- C4 authority: ECMAScript Math.round/floor/ceil semantics > pre-cutover L2Solo JS Math.* usage at commit b7df731ac > native js_round
- Semantic owner: l2-cold-world-core rng/rewards helpers + all f64 reward rule paths; row owner: cov-d1d8
- Public citations: `ecma262-math-round`, `l2solo-rust-cold-world-core-rng`, `l2solo-js-formulas`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Rounding.lean`; status `proven`; theorems `C4Spec.Proofs.Rounding.jsRound_half_tie_pos`, `C4Spec.Proofs.Rounding.jsRound_half_tie_neg`, `C4Spec.Proofs.Rounding.jsRound_below_half`, `C4Spec.Proofs.Rounding.jsRound_above_half`, `C4Spec.Proofs.Rounding.jsRound_zero`, `C4Spec.Proofs.Rounding.jsRound_neg_half`, `C4Spec.Proofs.Rounding.jsRound_intCast`, `C4Spec.Proofs.Rounding.jsRound_spec`, `C4Spec.Proofs.Rounding.jsRound_mono`, `C4Spec.Proofs.Rounding.jsFloor_intCast`, `C4Spec.Proofs.Rounding.jsFloor_fractional`, `C4Spec.Proofs.Rounding.jsFloor_le`, `C4Spec.Proofs.Rounding.jsFloor_lt_add_one`, `C4Spec.Proofs.Rounding.jsFloor_mono`, `C4Spec.Proofs.Rounding.jsCeil_intCast`, `C4Spec.Proofs.Rounding.jsCeil_ge`, `C4Spec.Proofs.Rounding.jsCeil_lt_add_one`, `C4Spec.Proofs.Rounding.jsCeil_fractional`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/f64-rounding-semantics.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/rng.rs::js_round`; runtime: `crates/l2-server/src/game_server/progression.rs::grant_kill_experience`, `crates/l2-server/src/game_server/death.rs::on_player_died`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Formulas.js`, `src/GameServer/ProgressionRates.js`, `src/GameServer/Progression/MobExperience.js`; symbols `hitChance`, `calcAcquiredExp`, `groupRate`, `rewards`
- Data audit: Vectors cover Math.round ties (0.5,1.5,2.5,3.5,-0.5,-1.5,-2.5,-3.5), near-half f64 values (0.49999999999999994, -0.5000000000000001, 2.4999999999999996, 2.5000000000000004), negatives, large integers, -0 cases (round(-0.5), round(-1e-9), ceil(-0.5), ceil(-0.5000000000000001), ceil(-1e-9)) and NaN/Infinity/-Infinity for round/floor/ceil; all expected values are generated by the Node runtime. Lean models exact-rational ties; -0 is recorded as a vector flag only.
- Gap status: `partial` - The exact rational rounding model is proven and f64 boundary values are pinned by Node reference vectors; bit-level f64 arithmetic and error-bound/interval models for powf/product order remain tested-only (per README f64 policy) and are tracked with the phase-2 verification expansion (#287). Native js_round implements ties-toward-+infinity; JS -0 is not represented in the Lean rational model.
- Issue: [#287](https://github.com/TON14/L2Solo/issues/287)
- Cross domains: D1, D2, D3
- Plan: Extend the D8 f64 model with interval/error-bound lemmas for the remaining f64 rule families (level-gap powf, party weights/cutoff, quest/resurrect scaling) while keeping runtime rules tested-only; keep js_round and Node reference vectors as the executable boundary contract.

##### `rng.roll_semantics` - RNG unit-interval bounds, roll boundary conventions and weighted/remainder draws

- Rule mapping: registry rule `rng.roll_semantics`
- Area: RNG bounds and roll semantics
- In scope: yes
- Formula: u in [0,1) on 53-bit grid; strictHit = u < chance; inclusiveHit = u <= chance; groupHit = chance > 0 && u*100 <= chance; critical = u*1000 < rate; weightedPick = first positive-weight item with u*total < prefix sum, else last positive-weight item; remainder = u*100 < remainderPct
- Model: C4Spec/Rng.lean sampleUnit/rollStrict/rollInclusive/rollGroup/rollCritical/clampChance/rawHitChance/hitChance/weightedPick model with boundary, monotonicity, clamp and weighted-tie proofs; hit/critical/weighted-drop vectors cross-checked against real Formulas/ProgressionRates. The model is the rule-level unit-interval/boundary contract; seeded RNG state and scheduling are out of scope.
- C4 authority: ECMAScript unit-interval roll conventions and C4 reference probability rules > pre-cutover L2Solo JS at commit b7df731ac > native SplitMix64 53-bit next_f64
- Semantic owner: l2-cold-world-core rng/hit_rules + l2-hot-combat-core CombatRng + rule-level drop/PK consumers; row owner: cov-d1d8
- Public citations: `l2solo-js-progression-rates`, `l2solo-js-hit-rules`, `l2solo-js-pk-drop-policy`, `l2solo-js-formulas`, `l2solo-rust-cold-world-core-rng`, `l2solo-rust-cold-world-core-hit-rules`, `l2solo-rust-hot-combat-core`
- Lean: module `crates/l2-c4-spec-lean/C4Spec/Rng.lean`; status `proven`; theorems `C4Spec.Proofs.Rng.sampleUnit_nonneg`, `C4Spec.Proofs.Rng.sampleUnit_zero`, `C4Spec.Proofs.Rng.sampleUnit_lt_one`, `C4Spec.Proofs.Rng.rollStrict_tie`, `C4Spec.Proofs.Rng.rollInclusive_tie`, `C4Spec.Proofs.Rng.rollStrict_zero_chance`, `C4Spec.Proofs.Rng.rollStrict_one_chance`, `C4Spec.Proofs.Rng.rollInclusive_zero_chance`, `C4Spec.Proofs.Rng.rollStrict_mono_chance`, `C4Spec.Proofs.Rng.rollInclusive_mono_chance`, `C4Spec.Proofs.Rng.rollGroup_zero`, `C4Spec.Proofs.Rng.rollGroup_100`, `C4Spec.Proofs.Rng.rollGroup_boundary_hit`, `C4Spec.Proofs.Rng.rollGroup_boundary_miss`, `C4Spec.Proofs.Rng.rollCritical_tie`, `C4Spec.Proofs.Rng.rollCritical_below`, `C4Spec.Proofs.Rng.rollCritical_zero`, `C4Spec.Proofs.Rng.clampChance_bounds`, `C4Spec.Proofs.Rng.clampChance_in_range`, `C4Spec.Proofs.Rng.hitChance_bounds`, `C4Spec.Proofs.Rng.hitChance_mid`, `C4Spec.Proofs.Rng.hitChance_low_clamp`, `C4Spec.Proofs.Rng.hitChance_high_clamp`, `C4Spec.Proofs.Rng.weightedPick_tie_next`, `C4Spec.Proofs.Rng.weightedPick_first`, `C4Spec.Proofs.Rng.weightedPick_zero_weight_skipped`, `C4Spec.Proofs.Rng.weightedPick_last_positive_fallback`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/rng-roll-semantics.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/rng.rs::ColdRng`, `crates/l2-cold-world-core/src/rng.rs::FastRng`, `crates/l2-cold-world-core/src/hit_rules.rs::hit_succeeds`, `crates/l2-cold-world-core/src/hit_rules.rs::roll_critical`, `crates/l2-hot-combat-core/src/lib.rs::CombatRng`, `crates/l2-hot-combat-core/src/lib.rs::resolve_melee_hit`; runtime: `crates/l2-server/src/game_server/kill_rewards.rs::on_npc_killed`, `crates/l2-server/src/game_server/death.rs::apply_pk_death_drop`, `crates/l2-server/src/game_server/combat.rs::start_player_melee_swing`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/ProgressionRates.js`, `src/GameServer/Combat/HitRules.js`, `src/GameServer/PkDropPolicy.js`, `src/GameServer/Formulas.js`; symbols `rollGroup`, `selectDropItem`, `rollDropAmount`, `melee`, `hitChance`, `rollCritical`, `enabled`
- Data audit: Vectors pin strict/inclusive ties (u=chance: strict misses, inclusive hits), zero/one boundaries, group 100/50/zero/minimum-chance boundaries, cold vs hot hit chance including the z-diff modifier (all hit vectors cross-checked against real Formulas.hitChance), weighted ties/zero weights/fallback (cross-checked against real ProgressionRates.selectDropItem), remainder strict boundary and critical tie (cross-checked against real Formulas.rollCritical).
- Gap status: `closed` - Rule-level unit-interval bounds, strict/inclusive tie conventions, group/hit/crit clamps, weighted selection tie/fallback and remainder boundaries are modeled and cross-checked against real Formulas and ProgressionRates. Seeded RNG implementation (SplitMix64 state) and scheduling/interleaving across unrelated systems are implementation concerns outside the rule-level model; per-pipeline draw order is pinned by the drop/spoil/PK-drop/restart vectors. Both conventions coexist and are pinned separately: cold hit_succeeds uses strict u < chance; hot melee resolve_melee_hit uses inclusive chance >= u.
- Issue: none
- Cross domains: D1, D2, D3, D4
- Plan: Extend the D8 model only for additional rule-level probability invariants if new RNG-consuming rules are registered; keep seeded replay and scheduling out of scope per the D8 row plan; keep per-pipeline draw counts pinned with each rule vector file.

##### `data.c4_table_schema` - C4 reference table schema invariants and hash-anchored inventory

- Rule mapping: registry rule `data.c4_table_schema`
- Area: C4 tables and schemas
- In scope: yes
- Formula: table schema invariants: experience strictly increasing length 80 with cap threshold at index 78; pet stats 12 x 81 rows with level-81 sentinel; active skills unique ids and pinned powers; skill tree 89 classes / 510 ids / 1,638 entries / 0 unresolved definitions; D2 baseline 195 source files / 9 expected sections
- Model: Data-verified schema-invariant vectors over the real reference tables plus table-schema-inventory.json (hash anchors, consumers, invariants); existing D2 data audit covers item/recipe/reward/shop tables.
- C4 authority: C4 public rule data and pre-cutover L2Solo data tables (experience/skills/pets/tree/NPC) at commit b7df731ac > native loaders
- Semantic owner: verification/c4 data audit + l2-world-data/data loaders (table consumers); row owner: cov-d1d8
- Public citations: `l2solo-js-experience-data`, `l2solo-js-active-skills-data`, `l2solo-js-pet-stats-data`, `l2solo-data-skills-tree`, `l2solo-js-npc-skills-data`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/c4-table-schema.json`
- Rust implementation: none
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `data/Templates/Experience/experience.json`, `data/Skills/Active/active.json`, `data/Skills/Tree/tree.json`, `data/Pets/c4-stats.json`; symbols `experience`, `levels`, `pLevel`, `rows`
- Data audit: c4-table-schema.json pins experience (80 strictly increasing thresholds, 1511275834/2099275834/4200000000), pet stats (972 rows, 12 ids x levels 1..81, sentinels 639402879/10000001/44612271), active skills (648 unique ids; 1016/1254/2014/2049/2062/2167/2179 powers and item ids), skill tree (89 classes, 510 ids, 1,638 entries, 0 missing definitions) and the D2 audit baseline (195 source files, 9 sections). Exhaustive item/recipe/reward/shop/NPC audits remain in data-audit/d2-baseline.json and the D2/D6/D7/D1+D8 oracle vector files; table-schema-inventory.json anchors 14 tables and records recipes.csv 782 rows. Evidence: `verification/c4/table-schema-inventory.json`, `verification/c4/data-audit/d2-baseline.json`
- Gap status: `partial` - The inventory and vectors verify the tables consumed by the D1/D8 rule models (14 tables incl. recipes.csv 782 rows; 5 linked audits) and link the existing D2 data audit (195 source files, 9 sections) and NPC/item/reward audits. A single exhaustive schema checker across every D2-D7/D8 data file is not claimed; residual data coverage is tracked by the D2 data audit/recipe closure (issue 318) and the phase-2 data/content coverage (issue 288).
- Issue: [#288](https://github.com/TON14/L2Solo/issues/288)
- Cross domains: D1, D2, D7
- Plan: Extend table-schema-inventory.json and c4-table-schema.json when new C4 tables become rule inputs; keep item/recipe/reward/shop/NPC audits authoritative in verification/c4/data-audit and D2/D7 vectors.
