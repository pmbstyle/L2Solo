# C4 Reference Model Coverage Matrix

> Generated from `coverage-matrix.json` by `verification/c4/check-coverage.py --write`. Do not hand-edit; `--check` fails when this file is out of sync.

Schema version: 1 - Generated: 2026-12-17 - Registry: `rule-registry.json` - Matrix base commit: `ecc75441a9cdf84b8c7d94a70227aaf276ca1678`

Scope: C4 reference model coverage across domains D1-D8; D2 coverage complete across the 40 discovery proposals (A-I: adena/items/stacks, inventory capacity/slots/weight/pickup, drops/spoil/Deep Blue/scatter, NPC shops/tax/buy/sell, warehouse capacity/fee/conservation/eligibility, player trade eligibility/escrow/settlement/capacity, craft recipe/level/limits/station, enchant target/chance/safe/outcome/crystal, private-store limits/settlement); D1 progression/rewards, D3 combat/skills/shots, D4 world, D7 Grand Boss overlay and D8 data/process rows remain as registered

## Summary

- Rows: **151**
- Registry rules mapped: **91**
- Open-gap rows: **54**
- Data-verified rows: **5**
- Out-of-scope boundaries: **7**
- Domains present: **8/8**
- Unmapped rows: **0** (enforced by `check-coverage.py`)

### Rows by domain

| Domain | Name | Rows | Registry rules | Open-gap | Data-verified | Out-of-scope |
| --- | --- | --- | --- | --- | --- | --- |
| D1 | Progression & rewards | 40 | 33 | 7 | 0 | 0 |
| D2 | Economy / inventory / trade / items | 46 | 40 | 9 | 2 | 0 |
| D3 | Combat / stats / skills / effects / enchant | 22 | 11 | 11 | 0 | 0 |
| D4 | World / actor rules | 14 | 6 | 7 | 0 | 1 |
| D5 | PvP / karma / PK, party / raid | 6 | 0 | 6 | 0 | 0 |
| D6 | Social / events | 6 | 0 | 6 | 0 | 0 |
| D7 | Quests / NPC / content rules | 5 | 1 | 4 | 1 | 0 |
| D8 | Data & cross-cutting | 12 | 0 | 4 | 2 | 6 |
| **Total** | | **151** | **91** | **54** | **5** | **7** |

### Rows by classification

| Classification | Rows | Definition |
| --- | --- | --- |
| `proven` | 12 | Lean 4 theorems prove the rule model and the rule is classified proven; requires a Lean module and non-empty theorem evidence. |
| `refined` | 0 | A Lean refinement theorem links an extracted Rust implementation to the proven model; requires Lean module/theorems plus refinement module/theorems. |
| `tested-only` | 73 | Behaviour is pinned by oracle vectors (or a documented vectors field) but not fully proven; required for runtime f64 paths. |
| `modeled-invariant` | 0 | The rule or invariant is expressed as a Lean model without a full behavioural proof. |
| `data-verified` | 5 | Reference data or a verification process control is verified by auditable evidence (data audit, oracle vectors or checker evidence). |
| `out-of-scope` | 7 | Implementation/platform boundary intentionally excluded from the C4 reference/Lean model; requires an explicit reason. |
| `open-gap` | 54 | Not yet modelled/registered or a known open gap; requires a concrete plan and, where known, an issue. |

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

## Domains


### D1 - Progression & rewards

Goal scope: All EXP/SP sources, cap/max-level, death/karma/PK-loss, resurrection (single/mass/pet), party/raid/command-channel, quest rewards/state, pet/servitor shares, Strong Type, event/rates/presets, experience table 1-78.

#### Area inventory

| Area | Rows |
| --- | --- |
| EXP/SP award sources and kill rewards | `exp.acquired_exp`, `exp.level_gap_factor`, `exp.overhit_bonus`, `exp.kill_pipeline_rounding`, `D1.sp-sources-caps` |
| Level cap, max-level and award clamping | `progression.max_level`, `progression.exp_cap_award`, `progression.level_resolution`, `progression.overcap_policy`, `D1.level-cap-award-clamping` |
| Death, karma and PK loss | `death.exp_loss_brackets`, `death.quarter_penalty`, `death.level_interval_rounding`, `death.lucky_protection`, `death.no_penalty_contexts`, `death.penalty_context_derivation`, `death.karma_item_drop`, `karma.exp_wash`, `pvp.kill_tally`, `D1.karma-pk-death-loss` |
| Resurrection (single, mass, pet) | `resurrect.restore_percent`, `resurrect.skill_recovery`, `resurrect.mass`, `resurrect.pet`, `resurrect.death_restoration`, `resurrect.entitlement_lifecycle`, `D1.mass-pet-resurrection` |
| Party, raid and command-channel rewards | `exp.party_bonus_table`, `exp.party_valid_cutoff`, `exp.party_shares`, `D1.command-channel-rewards` |
| Quest rewards and progression state | `quest.reward_scaling`, `quest.adena_scaling` |
| Pet and servitor reward shares | `servitor.exp_penalty`, `D1.pet-servitor-shares` |
| Strong Type reward scaling | `exp.strong_type_reward` |
| Event, rate and preset scaling | `rates.progression_profile`, `rates.preset_normalization`, `D1.event-rates-presets` |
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
| `pvp.kill_tally` | `pvp.kill_tally` | Death, karma and PK loss | tested-only | yes | proven | none | 1 | partial | m2-d1 | [#295](https://github.com/TON14/L2Solo/issues/295) |
| `servitor.exp_penalty` | `servitor.exp_penalty` | Pet and servitor reward shares | proven | yes | proven | none | 1 | open | m2-d1 | [#322](https://github.com/TON14/L2Solo/issues/322) |
| `D1.sp-sources-caps` | - | EXP/SP award sources and kill rewards | open-gap | yes | not-modeled | none | - | partial | d1-discovery | - |
| `D1.level-cap-award-clamping` | - | Level cap, max-level and award clamping | open-gap | yes | not-modeled | none | - | partial | d1-discovery | - |
| `D1.karma-pk-death-loss` | - | Death, karma and PK loss | open-gap | yes | not-modeled | none | - | partial | m2-2 | [#295](https://github.com/TON14/L2Solo/issues/295) |
| `D1.mass-pet-resurrection` | - | Resurrection (single, mass, pet) | open-gap | yes | not-modeled | none | 1 | open | m2-3-resurrect | [#295](https://github.com/TON14/L2Solo/issues/295) |
| `D1.command-channel-rewards` | - | Party, raid and command-channel rewards | open-gap | yes | not-modeled | none | - | planned | d1-discovery | - |
| `D1.pet-servitor-shares` | - | Pet and servitor reward shares | open-gap | yes | not-modeled | none | - | partial | d1-discovery | [#322](https://github.com/TON14/L2Solo/issues/322) |
| `D1.event-rates-presets` | - | Event, rate and preset scaling | open-gap | yes | not-modeled | none | - | partial | d1-discovery | - |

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
- Gap status: `partial` - Pure outcome matrix, tally transitions and karma formula proven and vectors cross-checked against PvpRules.js/Karma.js. Runtime only wires player-vs-bot kills; player-vs-player/summon credit and arena/siege/PvP-zone suppression at the caller remain open (issue 295).
- Issue: [#295](https://github.com/TON14/L2Solo/issues/295)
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
- Gap status: `open` - Pure table proven and vectors pin all mapped/nonzero/boundary skill ids; runtime hook absent (G-05, tracked in https://github.com/TON14/L2Solo/issues/322) and SummonState lacks the summon skill id. Owner EXP penalty application/rounding is documented but not wired.
- Issue: [#322](https://github.com/TON14/L2Solo/issues/322)
- Cross domains: D3

##### `D1.sp-sources-caps` - SP sources residual: giveSp, clan quest SP, pet/event SP and caps

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: EXP/SP award sources and kill rewards
- In scope: yes
- Formula: Kill/party/quest SP scaling is covered by exp.kill_pipeline_rounding, exp.party_* and quest.reward_scaling. Remaining SP sources and caps: Scroll of SP skill 2167 giveSp, clan quest SP (Q501/Q503, #292), pet SP cap 2,147,483,647, event/festival SP sources.
- Model: Kill/party/quest SP models exist; giveSp, clan SP rewards, pet SP cap and event SP are not yet modelled or registered.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-cold-world-core (rewards) and l2-server progression/quest paths; row owner: d1-discovery
- Public citations: `l2solo-js-progression-rates`, `l2solo-js-quest-step`, `l2solo-js-experience-reward`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No standalone SP-source/cap vectors yet; kill/quest SP remains covered by existing exp/quest vectors.
- Rust implementation: Discovery target: l2-cold-world-core rewards and l2-server progression/party/quest SP paths.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Progression/MobExperience.js, src/GameServer/Actor/Generics/ExperienceReward.js, src/GameServer/Quest/QuestStep.js, src/GameServer/World/Generics/NpcRewards.js
- Data audit: Planned: audit SP caps and reward tables against public C4/Lisvus/Mobius data.
- Gap status: `partial` - Kill/party/quest SP is covered by existing rules; servitor SP semantics are documented in servitor.exp_penalty. Open: Scroll of SP 2167 giveSp handler, clan quest SP Q501/Q503 (#292), pet SP cap and event SP.
- Issue: none
- Cross domains: D7
- Plan: With the hot-skill/quest slices, add giveSp handling and vectors, clan quest SP formula vectors, pet SP cap vectors and event SP rules; keep f64 SP rounding tested-only.

##### `D1.level-cap-award-clamping` - Level-cap residual: level-up skill awards and admin set-level clamp

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Level cap, max-level and award clamping
- In scope: yes
- Formula: Core cap/award rules are now registered (progression.max_level, progression.exp_cap_award, progression.level_resolution, progression.overcap_policy). Remaining scope: level-up skill selection by p_level (progression.level_up_skills) and admin-set-level clamp parity under contentCap.
- Model: C4Spec/Progression, ProgressionLean and C4Refinement models cover cap/award/level-resolution; level-up skill award selection and the admin tooling clamp are not yet modelled.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-progression-lean + l2-server progression; row owner: d1-discovery
- Public citations: `l2solo-js-progression-cap`, `l2solo-js-experience-reward`, `lisvus-playablestat`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - Cap/award/level-resolution vectors live with the new proven rule rows in oracle-vectors/progression-cap.json.
- Rust implementation: Reference models exist in crates/l2-progression-lean and crates/l2-c4-refinement-lean; record the runtime call-site map for cap/max-level helpers.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Progression/ProgressionCap.js, src/GameServer/Actor/Generics/ExperienceReward.js, src/GameServer/Actor/Generics/LevelUp.js
- Data audit: Planned: audit max-level and cap configuration/data values and level-up rollover behavior.
- Gap status: `partial` - Core cap/award/level-resolution/over-cap rules are registered (proven/tested-only with vectors); config validation is tested in config.rs. Residual: level-up skill awards (A5) and the admin set-level contentCap clamp difference (non-C4 tooling).
- Issue: none
- Cross domains: D8
- Plan: Register progression.level_up_skills with C4/D3 skill-tree vectors and tests; document or align the admin set-level clamp under contentCap; keep config validation in tests and do not claim Lean coverage for it.

##### `D1.karma-pk-death-loss` - Karma and PK death residual: item drops and death-context wiring

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Death, karma and PK loss
- In scope: yes
- Formula: Registered rules: death.penalty_context_derivation (source/clan/siege/arena mapping with vectors cross-checked against pre-cutover Die.js), death.karma_item_drop (PK drop policy, RNG order, eligibility, active-siege/arena skip and either-direction clan-war/PvP-zone guard criteria), karma.exp_wash and pvp.kill_tally. Remaining: player-vs-player kill credit, C4 non-karma NPC-killer drop decision, PvP-zone/festival/GM guards and arena/duel runtime model.
- Model: C4Spec/DeathPenalty, Karma and Pvp cover the no-penalty predicates, wash/lost and outcome/tally rules; death-context derivation and the PK-drop policy are pure Rust helpers pinned by oracle vectors and runtime tests. Arena/duel, PvP-zone, festival and GM models are absent.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server death/karma paths + l2-cold-world-core (death); row owner: m2-2
- Public citations: `l2solo-js-clan-war-runtime`, `l2solo-js-death-experience`, `l2solo-js-die`, `l2solo-js-karma`, `l2solo-js-pk-death-drop`, `l2solo-js-pk-drop-policy`, `l2solo-js-pvp-rules`, `l2solo-js-siege-runtime`, `lisvus-pc-death`, `lisvus-pcstat`, `lisvus-pvp-properties`, `lisvus-rates-properties`, `mobius-player`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - death-context-derivation.json and pk-item-drop.json pin the derivation and PK-drop rules; pk-item-drop.json is cross-checked through real PkDropPolicy.js and a Die.js replay with a PkDeathDrop stub (PkDeathDrop.js is not loaded); karma-exp-wash.json and pvp-kill-tally.json pin the integer rules, with Karma.js replay covering wash/lost only.
- Rust implementation: l2-server death.rs (context derivation + PK drop); l2-cold-world-core death.rs, karma.rs and pk_drop.rs; l2-c4-rules-core pvp.rs; C4Spec/DeathPenalty, Karma and Pvp.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Actor/Generics/Die.js, PkDeathDrop.js, ReceivedHit.js, Bot/AI/BotPvpThreats.js, Siege/Runtime.js, Siege/CastleSiege.js, Clan/ClanWarRuntime.js, Clan/ClanWarRules.js, World/ArenaDuelService.js, PkDropPolicy.js, Progression/DeathExperience.js
- Data audit: Lisvus Rates/PVP defaults for the PK drop audited (KarmaDropLimit=10, KarmaRateDrop=70, KarmaRateDropItem/Equip/EquipWeapon 50/40/10, MinimumPKRequiredToDrop=5); derivation mapping audited against Die.js/ReceivedHit and the siege/clan-war/arena helpers.
- Gap status: `partial` - death.penalty_context_derivation, death.karma_item_drop, karma.exp_wash and pvp.kill_tally are registered with vectors and runtime tests (owner path, active siege, outgoing clan war, PK-drop suppression, karma wash). Runtime PK eligibility hardcodes is_shadow/is_hero/is_newbie/pet_locked=false (pre-existing limitation); clan-war context reads SimClan bot-sim declarations only (player war requests are rejected). Open: arena/duel, PvP-zone, event, festival and killer-siege-NPC contexts; explicit no-penalty runtime caller; C4 non-karma NPC-killer drop branch; player-vs-player kill credit (issue 295).
- Issue: [#295](https://github.com/TON14/L2Solo/issues/295)
- Cross domains: D5
- Plan: Remaining M2-2 follow-ups: decide/implement the C4 non-karma NPC-killer drop branch with D2 item taxonomy (including real shadow/hero/newbie/pet-locked flags); wire death context for PvP zones, arena/duel, Seven Signs festival and killer siege guards when those models exist; implement player clan wars/player-vs-player kill credit; keep G-03 partial flags listed in the derivation rule.

##### `D1.mass-pet-resurrection` - Mass and pet resurrection runtime wiring (pure rules/vectors covered)

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Resurrection (single, mass, pet)
- In scope: yes
- Formula: 1254: caster-centered corpse_ally target selection (dead clan/alliance within radius 900, self excluded) with per-target WIT-scaled 1254 recovery and pending-death restoration; 2179: raw power 100 restores round(lostExp * clamp(recovery,0,100)/100) and recomputes pet level from data/Pets/c4-stats.json. Hot runtime still rejects both 1254 and 2179 explicitly.
- Model: Pure rules and vectors exist in resurrect.mass, resurrect.pet, resurrect.skill_recovery, resurrect.death_restoration and resurrect.entitlement_lifecycle (C4Spec/Resurrect.lean proofs for scope/selection/restore/pet/lifecycle). The hot multi-target cast flow and hot pet/summon domain remain unmodelled and unwired.
- C4 authority: C4 public skill data/Lisvus skill XML 1254 and 2179 > pre-cutover L2Solo JS Attack/PetRuntime/PetRules/SummonControl/DeathExperience at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server skills resurrection paths + missing hot pet/summon domain; row owner: m2-3-resurrect
- Public citations: `l2solo-js-attack`, `l2solo-js-skill-exec`, `l2solo-js-c4-skill-effects`, `l2solo-js-pet-runtime`, `l2solo-js-pet-rules`, `l2solo-js-summon-control`, `l2solo-js-backpack`, `lisvus-skills-xml-1200-1299`, `lisvus-skills-xml-2100-2199`, `lisvus-pet-instance`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: `oracle-vectors/resurrect-mass-pet.json`
- Rust implementation: pureCore: `crates/l2-cold-world-core/src/resurrect.rs::mass_resurrect_targets`, `crates/l2-cold-world-core/src/resurrect.rs::pet_revive_restored_exp`; runtime: `crates/l2-server/src/game_server/skills.rs::is_supported_resurrect_skill`, `crates/l2-server/src/game_server/skills.rs::handle_skill_use_request`, `crates/l2-server/src/game_server/skills.rs::apply_resurrection_skill`
- JS reference: commit `b7df731ac2c00d773611f4e354ed4615398aa414`; paths `src/GameServer/Actor/Attack.js`, `src/GameServer/Actor/Generics/SkillExec.js`, `src/GameServer/Pets/PetRuntime.js`, `src/GameServer/Pets/PetRules.js`, `src/GameServer/Npc/SummonControl.js`; symbols `resolveSkillTargets`, `startCast`, `revive`, `levelFor`, `revivePet`
- Data audit: 1254 base powers 0/20/30/40/50/55 and radius 900 audited from Lisvus 1200-1299.xml/pre-cutover active.json; 2179 power 100/item 6387 and pet EXP table audited from Lisvus 2100-2199.xml, pre-cutover active.json and data/Pets/c4-stats.json.
- Gap status: `open` - M2-3 moved mass target selection, per-target restore, pet revive formula and entitlement/restoration formulas from unmodelled to pure rules + vectors; runtime 1254/2179 remain explicitly rejected (ActionFailed 0x25) because no multi-target cast pipeline or hot pet domain exists (G-08, issue 295).
- Issue: [#295](https://github.com/TON14/L2Solo/issues/295)
- Cross domains: D3
- Plan: Keep explicit rejection of 1254/2179 until a multi-target cast flow and hot pet/summon domain exist; when added, wire selection/restore from l2-cold-world-core::resurrect with the existing rejection tests updated, and add real-request tests for mass targets and pet revive.

##### `D1.command-channel-rewards` - Command-channel reward rules

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Party, raid and command-channel rewards
- In scope: yes
- Formula: TBD: command-channel bonus/share/cutoff rules and their differences from standard party rewards
- Model: Planned: standard party bonus/cutoff/shares models exist (exp.party_*); command-channel-specific rules not yet modelled.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-party-core (shares) + l2-server party/command-channel paths; row owner: d1-discovery
- Public citations: none - No citation yet; the owning discovery round adds public C4/Lisvus/Mobius/pre-cutover JS citations before rule registration.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: Discovery target: l2-party-core and l2-server party/command-channel reward paths.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Actor/PartyRewardMath.js, src/GameServer/Actor/Generics/ExperienceReward.js, src/GameServer/World/Generics/NativePartyHubProtocol.js, src/GameServer/World/Generics/NativePartyProtocol.js
- Data audit: Planned: audit command-channel member/level rules and config defaults against Lisvus/Mobius.
- Gap status: `planned`
- Issue: none
- Cross domains: D5
- Plan: Audit C4 command-channel reward semantics (member count, bonus table, share/cutoff differences) against references and pre-cutover JS; add vectors and register rule ids; current exp.party_* rows cover standard party only.

##### `D1.pet-servitor-shares` - Pet and servitor reward residual: runtime hook and pet shares

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Pet and servitor reward shares
- In scope: yes
- Formula: servitor.exp_penalty is now registered and proven for the pure skill-id table (owner EXP multiplier 1 - pct/100, SP unaffected in JS). Remaining: runtime owner penalty hook (G-05), pet ownerShare, pet damage share, pet level penalty, pet XP rates/caps, pet death loss and full reward pipeline ordering.
- Model: C4Lean.Proofs.servitor_exp_penalty_spec proves the pure table; pet share/death formulas and the owner-application pipeline have no Lean model yet.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-cold-world-core (rewards) + l2-server pet/summon paths (not yet present); row owner: d1-discovery
- Public citations: `l2solo-js-npc-died`, `l2solo-js-c4-rules-native`, `lisvus-skill-summon`, `lisvus-summon-instance`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - The servitor penalty table vectors live in oracle-vectors/servitor-exp-penalty.json; pet-share vectors are not yet emitted.
- Rust implementation: crates/l2-c4-rules-verified::servitor_exp_penalty_pct exists but has no runtime call site; native l2-server has no pet attack/item domain yet (G-05).
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Actor/Generics/NpcDied.js, src/GameServer/Actor/Generics/ExperienceReward.js, src/GameServer/Npc/SummonControl.js
- Data audit: Planned: audit pet/servitor penalty percentages and share rules against public C4 data.
- Gap status: `partial` - servitor.exp_penalty pure table is proven and vector-pinned, but no runtime call site exists and SummonState lacks the summon skill id (G-05, tracked in issue 322). All pet share/death/reward rules remain unimplemented; public pet data citations still needed.
- Issue: [#322](https://github.com/TON14/L2Solo/issues/322)
- Cross domains: D3
- Plan: Wire the servitor owner EXP penalty once SummonState exposes the summon skill id; add pet ownerShare, damage-share, level-penalty, XP-cap, death-loss and reward-pipeline rules/vectors with public pet data; cross-link D3 hot pet/summon domain.

##### `D1.event-rates-presets` - Event rate residual: event reward overrides

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Event, rate and preset scaling
- In scope: yes
- Formula: rates.progression_profile and rates.preset_normalization are now registered (tested-only with vectors): profile composition, quest Adena rate fallback, epicDrop independence and G-07 xN parser divergence are documented. Remaining: event reward overrides (Seven Signs festival kill, Christmas drops) and any event multiplier composition.
- Model: Profile/preset composition is modelled only by oracle vectors (f64/string mapping); event reward overrides are planned and not yet modelled.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-cold-world-core (rewards) + l2-server progression rates; row owner: d1-discovery
- Public citations: `l2solo-js-progression-rates`, `lisvus-rates-properties`
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - Profile/preset vectors live in oracle-vectors/rates-profile.json; event override vectors are not yet emitted.
- Rust implementation: Discovery target: progression_preset_multiplier and kill/quest/drop rate consumers.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/ProgressionRates.js, src/GameServer/Events/Christmas.js, src/GameServer/Actor/Generics/NpcDied.js, src/GameServer/Quest/QuestStep.js
- Data audit: Planned: audit preset and event rate configuration values and compose order against public references.
- Gap status: `partial` - rates.progression_profile and rates.preset_normalization are registered and vector-pinned; G-07 xN extension and the JS-only L2NODE_PROGRESSION_RATE env override are documented (currentL2SoloBehavior; native reads only [General] progressionPreset). Open: event reward overrides and festival kill ordering.
- Issue: none
- Plan: Add event reward override rules/vectors (Seven Signs festival kill, Christmas drops) when event/D6 scope lands; keep G-07 as documented divergence unless product decides to restrict native presets.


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
| `npc.strong_type_max_hp` | `npc.strong_type_max_hp` | Strong Type NPC combat max HP | tested-only | yes | proven | none | 1 | closed | m4-npc | [#316](https://github.com/TON14/L2Solo/issues/316) |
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
- Gap status: `closed` - Hot spawn/respawn HP, the live max-HP snapshot read by StatusUpdate/vitals consumers (NpcInfo carries no HP slot) and overhit target_max_hp now use max(1, round_half_up(base * maxHpMul + 0)); cold bot spots scale max HP, the reward EXP coefficient (tmpl.exp, a level^2 coefficient; the pre-existing cold-bot level^2 approximation remains issue 302) and SP. Reward scaling was fixed in PR #434. C4Spec proves the exact rational rounding/clamp model; f64/f32 and skill lookup stay tested-only. Native production cold bots do not consume NpcColdRecord/progression_for_fight; see knownDivergences.
- Issue: [#316](https://github.com/TON14/L2Solo/issues/316)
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
| Clans and alliances | `D6.clans-alliances` |
| Clan wars | `D6.clan-wars` |
| Sieges, castles and clan halls | `D6.sieges-castles-clan-halls` |
| Seven Signs | `D6.seven-signs` |
| Olympiad, heroes and noblesse | `D6.olympiad-heroes-noblesse` |
| Manor, fishing and dimensional rift | `D6.manor-fishing-rift` |

#### Rows

| Row | Rule ID | Area | Classification | In scope | Lean | Refinement | Vectors | Gap | Owner | Issue |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `D6.clans-alliances` | - | Clans and alliances | open-gap | yes | not-modeled | none | - | planned | lead | [#297](https://github.com/TON14/L2Solo/issues/297) |
| `D6.clan-wars` | - | Clan wars | open-gap | yes | not-modeled | none | - | planned | lead | [#297](https://github.com/TON14/L2Solo/issues/297) |
| `D6.sieges-castles-clan-halls` | - | Sieges, castles and clan halls | open-gap | yes | not-modeled | none | - | planned | lead | [#297](https://github.com/TON14/L2Solo/issues/297) |
| `D6.seven-signs` | - | Seven Signs | open-gap | yes | not-modeled | none | - | planned | lead | - |
| `D6.olympiad-heroes-noblesse` | - | Olympiad, heroes and noblesse | open-gap | yes | not-modeled | none | - | planned | lead | - |
| `D6.manor-fishing-rift` | - | Manor, fishing and dimensional rift | open-gap | yes | not-modeled | none | - | planned | lead | - |

#### Row details

##### `D6.clans-alliances` - Clans and alliances

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Clans and alliances
- In scope: yes
- Formula: TBD: clan/alliance membership, privileges, crest/ally transitions and contribution rules
- Model: Planned: clan/alliance state invariant model.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-clan-core / l2-server clan paths; row owner: lead
- Public citations: none - No citation yet; the owning discovery round adds public C4/Lisvus/Mobius/pre-cutover JS citations before rule registration.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: Discovery target: crates/l2-clan-core and l2-server clan paths; issue 297 clan maintenance/parity residuals.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Clan/ClanRules.js, src/GameServer/Clan/ClanMembershipPolicy.js, src/GameServer/Clan/ClanAllianceRules.js, src/GameServer/Clan/ClanAllianceService.js
- Data audit: Planned: audit clan/alliance data and privilege tables.
- Gap status: `planned`
- Issue: [#297](https://github.com/TON14/L2Solo/issues/297)
- Cross domains: D5
- Plan: Model clan/alliance membership, privileges, crest/ally transitions and contribution rules; issue 297 tracks clan maintenance/parity residuals; add state invariants and data audits.

##### `D6.clan-wars` - Clan wars

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Clan wars
- In scope: yes
- Formula: TBD: clan war declaration/period/relation rules and death-penalty quartering interaction
- Model: Planned: clan war state/relation and quartering-interaction model.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-clan-core / l2-server clan war paths; row owner: lead
- Public citations: none - No citation yet; the owning discovery round adds public C4/Lisvus/Mobius/pre-cutover JS citations before rule registration.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: Discovery target: l2-server clan war relation paths; issue 297 player RelationChanged clan-war bits.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Clan/ClanWarRules.js, src/GameServer/Clan/ClanWarConfig.js, src/GameServer/Clan/ClanWarRuntime.js, src/GameServer/Clan/ClanWarPolicy.js
- Data audit: Planned: audit clan-war period/relation data and rules.
- Gap status: `planned`
- Issue: [#297](https://github.com/TON14/L2Solo/issues/297)
- Cross domains: D1, D5
- Plan: Model clan war declaration/period/relation rules and quartering interaction (cross-link D1 death.quarter_penalty runtime gap in issue 295); issue 297 tracks player clan-war relation bits; add rule models and vectors.

##### `D6.sieges-castles-clan-halls` - Sieges, castles and clan halls

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Sieges, castles and clan halls
- In scope: yes
- Formula: TBD: siege participation/relation, castle/clan-hall ownership and recovery multipliers, restart flags
- Model: Planned: siege/castle/clan-hall state and recovery invariant model.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-siege-core / l2-server siege and castle paths; row owner: lead
- Public citations: none - No citation yet; the owning discovery round adds public C4/Lisvus/Mobius/pre-cutover JS citations before rule registration.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: Discovery target: crates/l2-siege-core and l2-server siege/castle/clan-hall paths; issue 297 relation sync and recovery; issue 295 restart flags.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Siege/Rules.js, src/GameServer/Siege/CastleSiege.js, src/GameServer/Siege/PlayerSiege.js, src/GameServer/ClanHall/Policy.js, src/GameServer/ClanHall/Runtime.js
- Data audit: Planned: audit siege/castle/clan-hall data and recovery values.
- Gap status: `planned`
- Issue: [#297](https://github.com/TON14/L2Solo/issues/297)
- Cross domains: D1, D4
- Plan: Model siege participation/relation, castle/clan-hall ownership and recovery multipliers, and restart flags; issues 297 (relation sync/recovery) and 295 (restart destinations) track residuals; add invariants.

##### `D6.seven-signs` - Seven Signs rules

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Seven Signs
- In scope: yes
- Formula: TBD: Seven Signs registration, seal/victory state and reward rules
- Model: Planned: rule-level Seven Signs state and reward model.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server Seven Signs paths; row owner: lead
- Public citations: none - No citation yet; the owning discovery round adds public C4/Lisvus/Mobius/pre-cutover JS citations before rule registration.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: Discovery target: l2-server Seven Signs paths.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Events/SevenSigns/Rules.js, src/GameServer/Events/SevenSigns/Status.js, src/GameServer/Events/SevenSigns/Festival.js, src/GameServer/Events/SevenSigns/Mammon.js
- Data audit: Planned: audit Seven Signs data and reward rules.
- Gap status: `planned`
- Issue: none
- Cross domains: D7
- Plan: Inventory C4 Seven Signs registration, seal/victory state and reward rules; add data audits and vectors; cross-link D2/D7 rewards.

##### `D6.olympiad-heroes-noblesse` - Olympiad, heroes and noblesse

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Olympiad, heroes and noblesse
- In scope: yes
- Formula: TBD: Olympiad match/points, hero and noblesse status rules
- Model: Planned: rule-level Olympiad/hero/noblesse state model.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server Olympiad/noblesse paths; row owner: lead
- Public citations: none - No citation yet; the owning discovery round adds public C4/Lisvus/Mobius/pre-cutover JS citations before rule registration.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: Discovery target: l2-server Olympiad/hero/noblesse paths.
- JS reference: No pre-cutover JS files for Olympiad, heroes or noblesse found under src/GameServer at commit b7df731ac2c00d773611f4e354ed4615398aa414; confirm scope in discovery.
- Data audit: Planned: audit Olympiad and noblesse data/rules.
- Gap status: `planned`
- Issue: none
- Cross domains: D5
- Plan: Inventory Olympiad match/points, hero and noblesse status rules; add data audits and vectors; record unimplemented subsystems honestly as open-gap.

##### `D6.manor-fishing-rift` - Manor, fishing and dimensional rift

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Manor, fishing and dimensional rift
- In scope: yes
- Formula: TBD: rule-level manor, fishing and dimensional rift mechanics
- Model: Planned: rule-level subsystem models; unimplemented subsystems stay open-gap.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server manor/fishing/rift paths; row owner: lead
- Public citations: none - No citation yet; the owning discovery round adds public C4/Lisvus/Mobius/pre-cutover JS citations before rule registration.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: Discovery target: l2-server manor, fishing and dimensional rift paths.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Manor/ManorData.js, src/GameServer/Siege/CastleManor.js, src/GameServer/Items/DimensionalDiamondCatalog.js; no dedicated fishing or rift JS files found under src/GameServer.
- Data audit: Planned: audit manor/fishing/rift data and rule tables.
- Gap status: `planned`
- Issue: none
- Plan: Inventory rule-level manor, fishing and dimensional rift mechanics; confirm runtime/data availability and mark unimplemented subsystems with honest open-gap status; register rule ids where C4 semantics are defined.


### D7 - Quests / NPC / content rules

Goal scope: General quest runtime/state/reward; NPC skills/spawns; data/content audits; individual quests via data audit + representative invariants, not line-by-line Lean.

#### Area inventory

| Area | Rows |
| --- | --- |
| Quest runtime and state | `D7.quest-runtime-state` |
| Quest rewards and representative quest invariants | `D7.quest-rewards-representative` |
| NPC skills, spawns and templates | `D7.npc-skills-spawns-templates`, `npc.grand_boss_overlay` |
| Data/content audits | `D7.data-content-audits` |

#### Rows

| Row | Rule ID | Area | Classification | In scope | Lean | Refinement | Vectors | Gap | Owner | Issue |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `D7.quest-runtime-state` | - | Quest runtime and state | open-gap | yes | not-modeled | none | - | planned | lead | [#292](https://github.com/TON14/L2Solo/issues/292) |
| `D7.quest-rewards-representative` | - | Quest rewards and representative quest invariants | open-gap | yes | not-modeled | none | - | planned | lead | - |
| `D7.npc-skills-spawns-templates` | - | NPC skills, spawns and templates | open-gap | yes | not-modeled | none | - | planned | lead | - |
| `D7.data-content-audits` | - | Data/content audits | open-gap | yes | not-modeled | none | - | planned | lead | [#288](https://github.com/TON14/L2Solo/issues/288) |
| `npc.grand_boss_overlay` | `npc.grand_boss_overlay` | NPC skills, spawns and templates | data-verified | yes | not-modeled | none | 1 | partial | m5-boss | [#328](https://github.com/TON14/L2Solo/issues/328) |

#### Row details

##### `D7.quest-runtime-state` - Quest runtime and state

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Quest runtime and state
- In scope: yes
- Formula: TBD: quest start/step/talk/attack/kill transitions, party credit and persistence state
- Model: Planned: quest state-transition invariants; reward scaling is modelled in quest.reward_scaling.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-quest-core / l2-server quests; row owner: lead
- Public citations: none - No citation yet; the owning discovery round adds public C4/Lisvus/Mobius/pre-cutover JS citations before rule registration.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: Discovery target: crates/l2-quest-core and l2-server quests paths; issue 292 remaining onKill consumers.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Quest/QuestState.js, src/GameServer/Quest/QuestService.js, src/GameServer/Quest/QuestStep.js, src/GameServer/Quest/QuestRegistry.js, src/GameServer/World/Generics/NpcTalk.js
- Data audit: Planned: audit quest state data and representative quest flows.
- Gap status: `planned`
- Issue: [#292](https://github.com/TON14/L2Solo/issues/292)
- Cross domains: D1, D5
- Plan: Model generic quest runtime/state transitions with invariants; hook infrastructure delivered under issue 283 and remaining second-profession/clan/party onKill consumers tracked in issue 292; cross-link D1 quest.reward_scaling.

##### `D7.quest-rewards-representative` - Quest rewards and representative quest invariants

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Quest rewards and representative quest invariants
- In scope: yes
- Formula: TBD: representative quest reward rows and invariants beyond Q303/Q213/Q1002/Q1003
- Model: Planned: representative quest reward invariants and data audit; formula model is quest.reward_scaling.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-server quest reward data and l2-cold-world-core (rewards); row owner: lead
- Public citations: none - No citation yet; the owning discovery round adds public C4/Lisvus/Mobius/pre-cutover JS citations before rule registration.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: Discovery target: l2-server quest reward tables and l2-cold-world-core quest scaling.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Quest/QuestStep.js, src/GameServer/Quest/LowLevelDefinitions.js, src/GameServer/Quest/ForestWatchQuests.js, src/GameServer/Quest/BeginnerReward.js
- Data audit: Planned: extend representative quest row audit beyond current four rows.
- Gap status: `planned`
- Issue: none
- Cross domains: D1, D8
- Plan: Extend quest reward data audits and representative invariants beyond the four current rows (Q303/Q213/Q1002/Q1003); cross-link D1 quest.reward_scaling and D8 tables; add data audit vectors.

##### `D7.npc-skills-spawns-templates` - NPC skills, spawns and templates

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: NPC skills, spawns and templates
- In scope: yes
- Formula: TBD: NPC template, skill and spawn data/rule invariants (including Strong Type multipliers and quest NPC skills)
- Model: Planned: NPC data-invariant audit; Strong Type NPC combat max HP is registered as D3 npc.strong_type_max_hp.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-world-data NPC loaders and l2-server NPC templates; row owner: lead
- Public citations: none - No citation yet; the owning discovery round adds public C4/Lisvus/Mobius/pre-cutover JS citations before rule registration.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - oracle-vectors/npc-template-content.json belongs to npc.grand_boss_overlay (12 Grand Boss rows, public Lisvus cross-check, Strong Type non-application and RaidBossBalance residual); npc-strong-type-hp.json belongs to D3 npc.strong_type_max_hp; other NPC template/skill/spawn data invariants still need their own vectors.
- Rust implementation: Discovery target: l2-world-data NPC templates/skills/spawns and l2-server NpcTemplate loading.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Model/Npc.js, src/GameServer/Npc/Npc.js, src/GameServer/Npc/NpcSkills.js, src/GameServer/World/Generics/SpawnNpcs.js, src/GameServer/World/DayNightSpawnManager.js
- Data audit: Partial: Strong Type NPC skill bindings and base max HP audited in oracle-vectors/npc-strong-type-hp.json (588 NPCs = 584 catalog + 4 quest, 7 maxHpMul skills, 0 maxHpAdd bindings; per-NPC base/multiplier/effective max HP). Grand Boss overlay (12 NPC rows) is registered as npc.grand_boss_overlay with oracle-vectors/npc-template-content.json and data-audit/grand-boss-lisvus-reference.json. Remaining: full NPC skill binding/template/spawn catalogue audit.
- Gap status: `planned`
- Issue: none
- Cross domains: D3, D4, D8
- Plan: Audit NPC template/skill/spawn data against public C4 data; D3 npc.strong_type_max_hp (issue 316) now covers Strong Type runtime max HP and npc-strong-type-hp.json audits the 588 Strong Type bindings; npc.grand_boss_overlay applies the 12-row Grand Boss overlay (issue 328); remaining: full NPC skill catalogue/execution (#191/#192), spawn data audit and D8 tables.

##### `D7.data-content-audits` - Data/content audits

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Data/content audits
- In scope: yes
- Formula: TBD: data/content audit coverage (IDs, cross-references, drop/shop/spawn tables, schema invariants)
- Model: Planned: data-invariant and cross-reference audit model.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-world-data / data audit scripts; row owner: lead
- Public citations: none - No citation yet; the owning discovery round adds public C4/Lisvus/Mobius/pre-cutover JS citations before rule registration.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: Discovery target: l2-world-data loaders and data audit scripts.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/WorldDataNative.js, src/GameServer/Item/ItemTemplateIndex.js, src/GameServer/Knowledge/GameDataCatalogue.js, src/GameServer/Knowledge/SpawnCatalog.js
- Data audit: Planned: data/content audit inventory with hash-anchored citations.
- Gap status: `planned`
- Issue: [#288](https://github.com/TON14/L2Solo/issues/288)
- Cross domains: D8
- Plan: Establish data/content audit coverage and link representative audits per domain; issue 288 tracks data/content parity and test expansion; cross-link D2/D8 and record audit vectors.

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
- Plan: Remaining follow-ups: (1) resolve RaidBossBalance 0.75 policy under issue 335 and apply after the overlay if ported; (2) load overlay skillRows/skillTemplates with the NPC skill catalogue once NPC active skills exist (issues 191/192/293); (3) model template grandBoss/raidCurse/ai/race fields and D4 grandBossOwnerId/minion/spawn/respawn/location runtime; (4) optional Mobius C4 per-row cross-check (Mobius C4 uses different NPC ids for these bosses, so Lisvus npc.sql is the primary public reference here).


### D8 - Data & cross-cutting

Goal scope: C4 tables/schemas, authority/reference divergences, f64 mathematical models, RNG-bound/roll semantics, citations/privacy, coverage/metrics. Out-of-scope implementation/platform boundaries are also recorded here with justification.

#### Area inventory

| Area | Rows |
| --- | --- |
| C4 tables and schemas | `D8.c4-tables-schemas` |
| Authority order and reference divergences | `D8.authority-divergences` |
| f64 mathematical models and rounding semantics | `D8.f64-models` |
| RNG bounds and roll semantics | `D8.rng-roll-semantics` |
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
| `D8.c4-tables-schemas` | - | C4 tables and schemas | open-gap | yes | not-modeled | none | - | planned | lead | - |
| `D8.authority-divergences` | - | Authority order and reference divergences | open-gap | yes | not-modeled | none | - | planned | lead | - |
| `D8.f64-models` | - | f64 mathematical models and rounding semantics | open-gap | yes | not-modeled | none | - | planned | lead | - |
| `D8.rng-roll-semantics` | - | RNG bounds and roll semantics | open-gap | yes | not-modeled | none | - | planned | lead | - |
| `D8.citations-privacy-hygiene` | - | Citations, privacy and forbidden-token hygiene | data-verified | yes | not-applicable | not-applicable | - | closed | coverage | - |
| `D8.coverage-matrix-metrics` | - | Coverage matrix, metrics and registry schema | data-verified | yes | not-applicable | not-applicable | - | closed | coverage | - |
| `D8.oos-network-protocols` | - | Out-of-scope: network protocols and packet bytes | out-of-scope | no | not-applicable | not-applicable | - | not-applicable | lead | - |
| `D8.oos-sqlite-persistence` | - | Out-of-scope: SQLite and persistence implementation | out-of-scope | no | not-applicable | not-applicable | - | not-applicable | lead | - |
| `D8.oos-event-loop` | - | Out-of-scope: event loop, timers and scheduler | out-of-scope | no | not-applicable | not-applicable | - | not-applicable | lead | - |
| `D8.oos-ui-localization` | - | Out-of-scope: UI, HTML and localization | out-of-scope | no | not-applicable | not-applicable | - | not-applicable | lead | - |
| `D8.oos-anticheat-security` | - | Out-of-scope: anticheat and security | out-of-scope | no | not-applicable | not-applicable | - | not-applicable | lead | - |
| `D8.oos-performance` | - | Out-of-scope: performance as such | out-of-scope | no | not-applicable | not-applicable | - | not-applicable | lead | - |

#### Row details

##### `D8.c4-tables-schemas` - C4 tables and schemas

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: C4 tables and schemas
- In scope: yes
- Formula: TBD: schema invariants and hash-anchored citations for experience, NPC, item, skill, drop, shop and spawn tables
- Model: Planned: table/schema invariant inventory; the experience table is already covered by exp.experience_table.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: l2-world-data + verification/c4; row owner: lead
- Public citations: none - No citation yet; the owning discovery round adds public C4/Lisvus/Mobius/pre-cutover JS citations before rule registration.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: Discovery target: l2-world-data loaders and the tables consumed by rule models.
- JS reference: Not applicable: table/schema inventory over C4 data and public references; JS paths are recorded per rule row.
- Data audit: Planned: table/schema inventory with hash anchors.
- Gap status: `planned`
- Issue: none
- Cross domains: D1, D7
- Plan: Inventory all C4 tables consumed by rules with schema invariants and hash-anchored public citations; cross-link exp.experience_table and D7 data audits.

##### `D8.authority-divergences` - Authority order and reference divergences

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Authority order and reference divergences
- In scope: yes
- Formula: Not a numeric formula: canonical choice and accepted divergence record per rule
- Model: Planned: structured reference-divergence catalog (authority order, canonical source, divergent emulator behavior).
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: lead (C4 reference authority review); row owner: lead
- Public citations: none - No single citation for the divergence catalog yet; public references are cited inside gap-report and registry entries; add catalog citations in the divergence round.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: Not applicable: reference-divergence catalog over public sources and registry metadata.
- JS reference: Not applicable: reference-divergence catalog over public sources; JS paths are recorded per rule row.
- Data audit: Partially covered: gap-report.md and rule-registry knownDivergences; no structured divergence catalog yet.
- Gap status: `planned`
- Issue: none
- Plan: Make reference divergences machine-tracked: lift knownDivergences and reference-divergence entries from gap-report and registry into structured catalog rows with citations and the accepted canonical choice; keep gap-report.md in sync.

##### `D8.f64-models` - f64 mathematical models and rounding semantics

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: f64 mathematical models and rounding semantics
- In scope: yes
- Formula: TBD: error-bound/rounding models for f64 rules (level-gap powf, overhit ratio, party weights/cutoff, quest/resurrect scaling)
- Model: Planned: exact-rational or interval/error-bound models usable by Lean; f64 rules stay tested-only until proven.
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: lean-infra + lead (C4 mathematical models); row owner: lead
- Public citations: none - No citation yet; the owning discovery round adds public C4/Lisvus/Mobius/pre-cutover JS citations before rule registration.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: Applies to f64 paths in l2-cold-world-core rewards, l2-party-core shares and l2-c4-rules-core resurrect.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Progression/MobExperience.js, src/GameServer/Progression/OverhitReward.js, src/GameServer/Actor/PartyRewardMath.js, src/GameServer/Quest/QuestStep.js, src/GameServer/Formulas.js
- Data audit: Not applicable to model design; existing oracle vectors pin f64 expected values within 1e-9 relative tolerance.
- Gap status: `planned`
- Issue: none
- Cross domains: D1, D3
- Plan: Define error-bound/rounding models for the f64 rules currently classified tested-only; determine exact-rational or interval models usable by Lean and keep tested-only until proven.

##### `D8.rng-roll-semantics` - RNG bounds and roll semantics

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: RNG bounds and roll semantics
- In scope: yes
- Formula: TBD: uniform range bounds (inclusive/exclusive), roll composition, RNG consumption order and seeded replay semantics
- Model: Planned: rule-level probability bounds and consumption invariants; separate from RNG implementation/scheduling (out of scope).
- C4 authority: C4 client/public C4 (https://l2hub.info/c4/...) > public C4 reference emulators at pinned commits > pre-cutover L2Solo JS reference at commit b7df731ac2c00d773611f4e354ed4615398aa414
- Semantic owner: lead (determinism/RNG rules); row owner: lead
- Public citations: none - No citation yet; the owning discovery round adds public C4/Lisvus/Mobius/pre-cutover JS citations before rule registration.
- Lean: status `not-modeled`
- Refinement: status `none`
- Oracle vectors: none - No oracle vectors yet; add parity/data vectors with the rule (see plan).
- Rust implementation: Discovery target: deterministic RNG consumers in l2-hot-combat-core and l2-server drop/combat paths.
- JS reference: Pre-cutover JS at commit b7df731ac2c00d773611f4e354ed4615398aa414: src/GameServer/Combat/HitRules.js, src/GameServer/Actor/Generics/NpcDied.js, src/GameServer/World/Generics/SpawnItem.js, src/GameServer/Npc/SpoilSweep.js
- Data audit: Planned: audit roll ranges from C4/Lisvus/Mobius data and pre-cutover JS.
- Gap status: `planned`
- Issue: none
- Cross domains: D4
- Plan: Model RNG-bound and roll semantics (uniform ranges, inclusive/exclusive bounds, consumption order, seeded replay) and distinguish implementation/scheduling concerns (out of scope) from rule-level probability invariants.

##### `D8.citations-privacy-hygiene` - Citations, privacy and forbidden-token hygiene

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Citations, privacy and forbidden-token hygiene
- In scope: yes
- Formula: Not a numeric formula: public https citations, hash anchors and forbidden-token hygiene
- Model: Process control: check-citations.py validates citation closure, public https URLs, hash metadata and scans verification/c4 for forbidden tokens; check-coverage.py scans matrix files with the same patterns.
- C4 authority: No C4 numeric authority; public-reference hygiene, coverage metrics and checking policy for the C4 reference model.
- Semantic owner: verification/c4 tooling (coverage/checkers); row owner: coverage
- Public citations: none - No C4 citation applies: this is a verification/process control; evidence is recorded in dataEvidence.
- Lean: status `not-applicable`
- Refinement: status `not-applicable`
- Oracle vectors: none - Not applicable: checker/process evidence, no oracle vectors.
- Rust implementation: Not applicable: verification tooling (Python checkers).
- JS reference: Not applicable: verification tooling.
- Data audit: Verified by verification/c4/check-citations.py --check (citation closure, public https URLs, hash metadata, forbidden-token scan across verification/c4) and verification/c4/check-coverage.py --check (forbidden-token scan of matrix files). Evidence: `verification/c4/check-citations.py`, `verification/c4/check-coverage.py`
- Gap status: `closed`
- Issue: none

##### `D8.coverage-matrix-metrics` - Coverage matrix, metrics and registry schema

- Rule mapping: planned area or boundary (no registry rule yet)
- Area: Coverage matrix, metrics and registry schema
- In scope: yes
- Formula: Not a numeric formula: row/domain/status counts and closure checks
- Model: Process control: check-coverage.py validates 0 unmapped rows, 8 domains, registry/matrix rule closure, status consistency, citation/vector/Lean closure and JSON/MD sync; metrics are rendered in coverage-matrix.md.
- C4 authority: No C4 numeric authority; public-reference hygiene, coverage metrics and checking policy for the C4 reference model.
- Semantic owner: verification/c4 tooling (coverage/checkers); row owner: coverage
- Public citations: none - No C4 citation applies: this is a verification/process control; evidence is recorded in dataEvidence.
- Lean: status `not-applicable`
- Refinement: status `not-applicable`
- Oracle vectors: none - Not applicable: checker/process evidence, no oracle vectors.
- Rust implementation: Not applicable: verification tooling (Python checkers).
- JS reference: Not applicable: verification tooling.
- Data audit: Verified by verification/c4/check-coverage.py --check: 0 unmapped rows, all 8 domains, registry/matrix rule closure, status consistency, citation/vector/Lean closure and MD sync; summary metrics rendered in coverage-matrix.md. Evidence: `verification/c4/check-coverage.py`, `verification/c4/coverage-matrix.json`
- Gap status: `closed`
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
