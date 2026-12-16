# C4 Progression & Rewards Gap Report

Analysis baseline: worktree commit `50cf7912b2b93a9241e8b401ac3edeca1c50ea20`; the branch is rebased onto upstream develop after PRs #433/#434 and records the PR #434 resolutions. Authoritative public references and pinned commits are listed in `README.md` and `citations.json`. This report compares the C4/public reference rules and pre-cutover L2Solo JS at commit `b7df731ac2c00d773611f4e354ed4615398aa414` against the Rust pure cores and runtime call sites at that baseline. The D1 discovery slice (`feat/c4-d1-slice`, on top of the coverage branch) additionally fixes quest Adena scaling in `config.rs`/`quests.rs`/`l2-cold-world-core`, registers the D1 foundation rules and vectors, and adds C4Spec Karma/Pvp/Quest Adena proofs.

Verification used for this report:

- `node verification/c4/gen-oracle-vectors.mjs --check` with project Node v22.23.0: 17 vector files, 1137 vectors, hashes match.
- `python3 verification/c4/check-citations.py --check`: 26 rules, 75 citations, 17 vector files, 1137 vectors, hashes match, forbidden-token scan clean.
- `python3 verification/c4/check-coverage.py --check`: 89 rows (26 registry rules, 54 open-gap, 2 data-verified, 7 out-of-scope), 8 domains, 0 unmapped, forbidden-token scan clean.
- `verification/check-proofs.sh c4-spec`: 266 clean-room C4Spec theorems build and audit with only standard axioms (propext, Classical.choice, Quot.sound); no sorry/admit.
- Exhaustive death-rounding cross-check over all 78 C4 levels and both normal/quartered modes: 156/156 JS float-order results equal the integer round-half-up formula.

## 1. Confirmed player-core discrepancies

### G-01 High - Resurrection restore percent lacks the base floor (real bug)

- Rule: `resurrect.restore_percent`.
- Classification: real bug in `l2-c4-rules-core`, affecting the hot runtime resurrection path.
- Evidence: `crates/l2-c4-rules-core/src/lib.rs:160-170` (`calc_resurrect_restore_pct`) computes `scaled = base_power * base_stat_mod(STAT_WIT, caster_wit)` and clamps it to `[0, min(base_power + 20, 100)]`. It never floors the result at `base_power`.
- Reference: L2J Lisvus `core/java/net/sf/l2j/gameserver/skills/Formulas.java` (`calculateSkillResurrectRestorePercent`) scales by the WIT bonus, caps the extra at base+20, caps at 100, and then floors at the base value. The C4 public/lisvus rule therefore treats lower-than-base WIT modifiers as no reduction.
- Concrete example: base power 70 and caster WIT 10 (`WIT_BONUS_PCT[10] = -39`, modifier 0.61) gives `70 * 0.61 = 42.7` in current Rust/JS versus 70 in the Lisvus/C4 reference. For WIT at or above 20 (modifier >= 1.0) current Rust matches Lisvus because the lower clamp is inactive.
- Runtime call site: `crates/l2-server/src/game_server/skills.rs:616-620` scales skill 1016 through this helper; `apply_resurrection_skill` at `skills.rs:1793-1870` uses the resulting percent.
- Oracle coverage: `oracle-vectors/resurrect-restore.json` contains WIT 1..99 x base powers 0,30,40,50,60,70,100 from the Lisvus formula plus exact-rational arithmetic; vectors whose current implementation differs carry `currentL2SoloBehavior`.
- Reference divergence: L2J Mobius C4 `Formulas.calculateSkillResurrectRestorePercent` also has the base floor, but its +20 branch adds 20 to the scaled value and its hard cap is 90; it is not used as the canonical expected value.
- Recommended action: add the base floor to `calc_resurrect_restore_pct` for finite base powers between 0 and 100, preserving the existing 0 and 100 special cases. No registry rule claims an f64 proof; this remains tested-only.
- Status: **fixed** in https://github.com/pmbstyle/L2Solo/pull/434 (commit `0a5f4a7e1`): `calc_resurrect_restore_pct` clamps to `[base_power, min(base+20, 100)]`; the Shillien Oracle real-request test now expects 70% / 1608 restored / total 54,311, with low-WIT and positive-control unit tests.

### G-02 High - Hot kill rewards omit the Strong Type maxHpMul multiplier (real bug)

- Rule: `exp.strong_type_reward` (also affects `exp.acquired_exp` consumers and `exp.kill_pipeline_rounding`).
- Classification: real bug in the hot runtime reward path; the cold path already applies the multiplier.
- Evidence: at this baseline hot solo `crates/l2-server/src/game_server/progression.rs:297-299` used `npc.template.level`, `npc.template.exp` and `npc.template.sp` directly through `calc_acquired_exp`; hot party `crates/l2-server/src/game_server/party_rewards.rs:246-247` did the same. Neither multiplied by the NPC permanent `maxHpMul` (Strong Type). Cold `crates/l2-cold-world-core/src/rewards.rs` (`progression_for_fight`, now lines 303-355, maxHpMul at 329-338) already multiplied EXP and SP by `max_hp_mul`.
- Pre-cutover JS: `src/GameServer/Npc/Npc.js` (`fetchRewardMaxHpMultiplier`, `fetchAcquiredExp`, `fetchRewardSp`) multiplies both rewards by `EffectStats.multiplier(this, maxHpMul)`. `src/GameServer/Npc/NpcSkills.js` resolves the permanent skill multiplier; `data/Npcs/Skills/c4_mobius_monsters.json` gives NPC 794 and 798 skill 4303.
- Reference data comparison:
  - Blade Stakato 794: l2_solo coefficient `1.251041046996` at level 41 gives `41^2 * coefficient = 2103.000000000276` before rounding (2103 rounded). Lisvus `npc` row 794 stores base EXP 2103 / SP 137 and `L2NpcInstance.getExpReward/getSpReward` multiplies by the MAX_HP stat; with Strong Type 4303 that is 2x, yielding 4206 / 274. Mobius C4 row 20794 stores acquire exp 4206 / sp 274. The l2_solo hot JS scaling therefore matches both effective references at 4206 / 274; the current Rust hot path awards 2103 / 137.
  - Water Giant 798: level 45 coefficient `1.28987654321` gives 2612.0000000002497 (2612 rounded), Strong Type 4303 = 2x, effective 5224 / 362; Lisvus effective 5224 / 362 and Mobius row 20798 stored 5224 / 362 agree.
  - Gremlin 5198 (and legacy id 1): no Strong Type maxHpMul (skill 4302 only, multiplier 1); all three sources agree on 29 / 2. Note that the base `data/Npcs/npcs.json` row for id 1 stores 29.39 but the loader overrides legacy id 1 with the 29 row; the loaded value matches the references.
- Oracle coverage: `oracle-vectors/npc-coefficient-comparison.json` (four NPC rows with stored vs effective values) and `oracle-vectors/exp-acquired.json` (generic Strong Type scaling cases).
- Scope note: at this baseline the inspected hot reward call sites only read `template.exp`/`template.sp`; no hot static NPC skill multiplier was applied there. The D1 slice updated the registry runtime notes and line ranges: solo `progression.rs:301-303`, party `party_rewards.rs:251-252`, loader `data_loader.rs:2945-2954` (`apply_npc_strong_type_max_hp_muls`). Whether a broader hot NPC static-skill pipeline also affects NPC max HP is outside the reward-only conclusion of this report and is tracked in issue 316.
- Recommended action: apply the NPC permanent `maxHpMul` multiplier (the same value used by the cold path and pre-cutover JS) to hot solo and party base EXP and SP before the level-gap factor. Keep the cold/hot reward scaling consistent.
- Status: **fixed** in https://github.com/pmbstyle/L2Solo/pull/434 (commit `0a5f4a7e1`): `NpcTemplate.strong_type_max_hp_mul` is loaded from `data/Npcs/Skills/*.json` and the `data/Pets/c4-quest-npcs.json` `skills` rows (deduplicated by NPC/skill/level) and applied to hot solo and party base EXP/SP before the gap factor; tests pin 794 = 4206/274, 798 = 5224/362, quest NPC 919 = 321/14, Gremlin 5198 = 29/2. Hot NPC combat max HP Strong Type scaling remains open in https://github.com/TON14/L2Solo/issues/316.

### G-03 High - Runtime death context does not wire quartering or no-penalty contexts (runtime gap)

- Rules: `death.quarter_penalty`, `death.no_penalty_contexts` (and `death.lucky_protection` context overrides).
- Classification: real runtime wiring gap; the pure core `crates/l2-cold-world-core/src/death.rs` implements the full `DeathPenaltyContext` and `death_no_penalty_reason` priority order.
- Evidence: `crates/l2-server/src/game_server/death.rs:62-78` constructs `DeathPenaltyContext { killer_playable, lucky_skill, ..Default::default() }`. Every other field (arena, event, duel, pvp_zone, siege_zone, siege_participant, killer_siege_npc, clan_war, festival, explicit_no_penalty, lucky) remains false. The code comment itself notes that arena/event/duel/PvP-zone/siege/clan-war/festival contexts are covered by the helper/tests only and points to issue #295.
- Reference: pre-cutover JS `src/GameServer/Progression/DeathExperience.js` (`noPenaltyReason`, `calculateLoss`) exempts explicit noPenalty, arena/event/duel, Lucky/lucky, PvP zone with a playable killer outside a siege zone, and siege participants in a siege zone; clan war/festival quarter the bracket loss.
- Impact: live players are currently charged the full death EXP loss in situations where the JS/C4 context rules would exempt them (for example PvP-zone kills by a playable character, siege participant deaths, arena/event/duel deaths), and clan-war/festival deaths are never quartered. Pure-core oracle vectors `death-no-penalty.json` and `death-exp-loss.json` cover the expected behavior.
- Recommended action: derive the context flags at the runtime death call site from zone/siege/clan-war/festival/event/duel state and pass them into `DeathPenaltyContext`; also pass the optional explicit no-penalty reason if the runtime supports custom reasons (see G-04).

## 2. Lower-severity implementation and runtime gaps

### G-04 Low - Explicit no-penalty custom reason is not representable

- `DeathPenaltyContext` has `explicit_no_penalty: bool` but no reason string; `death_no_penalty_reason` always returns the fixed `explicit_no_penalty` string. JS returns `context.reason || explicit_no_penalty`. Vector `ctx-explicit-reason` in `oracle-vectors/death-no-penalty.json` records the JS expectation `arena_custom`.
- Classification: parity gap, low severity. Only affects callers that supply a custom reason string; not a C4 numeric rule.

### G-05 Low - Pet damage share, pet owner share and servitor EXP penalty are absent from the native reward pipeline

- Pre-cutover JS `NpcDied.js` applies `PetRuntime.rewardDamage` to the base EXP/SP before party shares, then awards pet owner share and multiplies by `(1 - servitorExpPenaltyPct / 100)` before `experienceReward`. `l2-c4-rules-verified::servitor_exp_penalty_pct` exists, and the D1 slice now registers it as `servitor.exp_penalty` (proven via `C4Lean.Proofs.servitor_exp_penalty_spec`, with `oracle-vectors/servitor-exp-penalty.json` pinning all mapped/boundary skill ids and Lisvus XML expPenalty values). No runtime call site uses it in `crates/l2-server` yet, and `SummonState` lacks the summon skill id.
- The native server currently has no pet attack/item domain (`crates/l2-server/src/game_server/client_requests.rs` marks pet requests as having no native domain yet), so there is no active pet reward formula to be wrong. Treat this as an unimplemented-feature compatibility gap rather than a current numeric mismatch. Revisit when native pets/summons are wired.
- Reference divergence: Lisvus solo applies the servitor penalty to EXP only, while `L2Party.distributeXpAndSp` applies it to EXP and SP; pre-cutover JS and the `servitor.exp_penalty` rule follow EXP-only.

### G-06 Low - Overhit context consumption edge when no party participants are eligible

- Pre-cutover JS consumes an overhit context and can emit SystemMessage 361 even if the participant list is empty. In the hot Rust path, `party_rewards.rs:210-213` returns before `take_overhit_input` (line 237) when no participants qualify; the solo path consumes overhit at `progression.rs:279` before its own distance checks. This can leave a stale overhit context in the edge case where a kill has no eligible participants. No normal in-range solo/party kill is affected.

### G-07 Low - Native preset parser accepts x<N> values that pre-cutover JS treats as x1

- Rust `crates/l2-cold-world-core/src/rewards.rs:498-513` (`progression_preset_multiplier`) accepts any positive numeric `x<number>` for QA tooling. Pre-cutover JS `src/GameServer/ProgressionRates.js` (`normalizePreset`) accepts only `x1`, `x10`, `x50` and otherwise falls back to `x1`.
- Normal presets are identical. A configured preset such as `x2` would differ (Rust 2 vs JS 1). This is an intentional/documented divergence in Rust comments, but it is still a reference parity difference for non-standard configuration.

### G-08 Low - Successful mass/pet resurrection paths are still follow-ups

- Pre-cutover JS scales both skills 1016 and 1254 through `calcResurrectRestorePercent`. The native runtime scales 1016 and explicitly rejects mass resurrection 1254 and pet resurrection 2179. The formula in `oracle-vectors/resurrect-restore.json` is shared, but those runtime paths remain unimplemented rather than wrong.
- Issue #295 wording stale note: scrolls 2014, 2049 and 2062 are **supported** as raw-power single-target resurrections (2014 power 0; 2049/2062 power 100), not unimplemented group resurrections. Only mass 1254 (clan/alliance target expansion with WIT-scaled base 0/20/30/40/50/55) and pet 2179 (raw power 100, item 6387) remain unwired. The registry runtime-gap note for `resurrect.restore_percent` and the D1 coverage row were corrected accordingly.

### G-09 Medium (fixed in this branch) - Quest Adena reward scaling was not applied in native

- Rule: `quest.adena_scaling`.
- Classification: real parity bug in the native quest reward path; D1 confirmed `quest_adena_rate` was hard-coded to `1.0` in `crates/l2-server/src/game_server/quests.rs` `build_actor_context`, and config had no `General.questAdenaRate`.
- Reference: pre-cutover `ProgressionRates.buildProfile` computes `questAdena = numberOr(questAdenaRate ?? questRewardRate, 1) * preset`; `DeclarativeQuest.buildActorCtx` passes it as `questAdenaRate`; `QuestService.rewardAdena` floors `authoredAdena * questAdena`; the native declarative `compute_rewards` already floors `(adena * ctx.quest_adena_rate)`.
- Concrete reproduction (RED before fix): Q303 authored Adena 1000 at preset x10 and questRewardRate 3.0 granted 1000 instead of 30000; Q257 10-item turn-in (100 sale + 1000 bonus = 1100 authored) granted 1100 instead of 33000; Q303 with `questAdenaRate = 2.0` granted 1000 instead of 20000. The new Rust tests were run with the rate temporarily forced to 1.0 to confirm the assertions fail (Q257 1100 vs 33000; Q303 override 1000 vs 20000).
- Fix in this branch (`feat/c4-d1-slice`): added optional `General.questAdenaRate` (fallback `questRewardRate`) in `config.rs`; added pure `l2-cold-world-core::rewards::quest_adena_rate`; computed the effective preset x rate in `quests.rs::effective_quest_adena_rate` and passed it into every `ActorContext`; updated `config/default.ini` comments and config/docs; added Q303/Q257/override/x1 Rust tests (all green), `oracle-vectors/quest-adena-scaling.json` (cross-checked against real `ProgressionRates.profile()`), and C4Spec `questAdenaReward` floor proofs.
- Status: **fixed in this branch**; default x1/rate 1 behaviour remains authored Adena (negative control 1000). No issue opened before the fix; fold into the D1 slice PR.

## 3. Reference divergences (not L2Solo bugs)

These are recorded so future audits do not switch the canonical rule based on one emulator:

1. **Death EXP brackets** (`death.exp_loss_brackets`): L2J Lisvus `L2PcInstance.deathPenalty` uses a linear taper `-0.07 * level + 6.5` and a karma EXP loss rate; L2J Mobius C4 `Player.calculateDeathExpPenalty` uses per-level `ExperienceLossData` values from 10.0% down to 1.5% with a 10% interval cap. Neither matches the canonical C4 10%/7%/4% bracket rule used by the pre-cutover JS `DeathExperience` -> `C4RulesNative.deathExpLossBps` and the proven Rust `death_exp_loss_bps`. The oracle vectors follow the canonical 10/7/4 rule.
2. **Party bonus 9th entry** (`exp.party_bonus_table`): Mobius C4 `Party.BONUS_EXP_SP` has 8 entries (1.0 through 1.67), so 9+ members cap at 1.67. Lisvus `L2Party._bonusExpSp` and pre-cutover `PartyRewardMath` use 9 entries ending at 1.71. Our vectors use 1.71.
3. **Party cutoff formula and defaults** (`exp.party_valid_cutoff`): Lisvus AUTO uses the marginal-bonus cutoff formula that pre-cutover `PartyRewardMath` implements. Mobius C4 AUTO uses `sqLevel >= sqLevelSum / (listSize * listSize)`. Config defaults also differ: Lisvus defaults `PartyXpCutoffMethod=percentage` (3.0), while Mobius C4 defaults to `PartyXpCutoffMethod=level` with `PartyXpCutoffLevel=20`. l2_solo follows the Lisvus AUTO formula; the vectors follow that formula.
4. **Resurrection restore cap** (`resurrect.restore_percent`): Lisvus caps extra restoration at base+20 and hard-caps at 100; Mobius floors at base but adds 20 to the already-scaled value in its >20 branch and hard-caps at 90. The canonical oracle vectors use Lisvus base+20/100 with base floor.
5. **Lucky level gate** (`death.lucky_protection`): Mobius C4 `Player.isLucky` gates at level <= 9; pre-cutover JS `DeathExperience.hasLuckyProtection` and current Rust use level <= 4. The Lisvus `deathPenalty` method inspected has no Lucky check. Our vectors use level <= 4 with Lucky skill 194 (plus the context lucky override).
6. **Strong Type data shapes** (`exp.strong_type_reward`): Lisvus stores base EXP/SP in its NPC table and multiplies by the MAX_HP stat in the reward getters; Mobius stores already-scaled acquire EXP/SP in NPC XML. Both effective values agree with l2_solo coefficient x level^2 x maxHpMul for the inspected NPCs.
7. **Level-gap reference branches** (`exp.level_gap_factor`): Mobius adds high-character-level negative-gap multipliers for levels above 84 and a level-difference cutoff; the C4 cap is 78 so those branches are outside the C4 range. Lisvus contains optional exponent configuration paths; the default `5/6` power branch is the canonical rule.
8. **Level-gap / damage-distribution model**: Lisvus and Mobius scale NPC EXP/SP by damage dealt over total damage/HP in their attackable reward methods, while pre-cutover L2Solo awards the full template reward per kill to the eligible killer/party. This is a broader reference architecture difference outside the per-kill formula scope of this batch; it is noted so future comparisons do not mistake one damage share for a formula bug.
9. **Over-cap award policy** (`progression.overcap_policy`): an intentional L2Solo staged-progression extension. Native kill/party/quest awards preserve an over-cap character level and EXP; pre-cutover JS `ExperienceReward` clamps EXP and lowers an over-cap character to the effective cap, while JS `Database.applyQuestStep` preserves level but clamps EXP. Only configurations where contentCap/maxLevel is below a stored character's level are affected. Vectors record the reference outcome and native `currentL2SoloBehavior`.
10. **PvP flag duration** (`pvp.kill_tally`): L2Solo `PvpRules.FLAG_MS = 15000` is explicitly "ours, not C4"; Lisvus `PVP.properties` defaults are `PvPVsNormalTime=40000` and `PvPVsPvPTime=20000`. The rule vectors record the L2Solo constant and both Lisvus defaults; the duration is not changed in this slice.
11. **Servitor EXP penalty party SP path** (`servitor.exp_penalty`): Lisvus solo applies the penalty to EXP only, while `L2Party.distributeXpAndSp` applies `(1 - penalty)` to both EXP and SP. Pre-cutover JS and the rule follow EXP-only; the pure table is what is proven/vector-pinned.
12. **Karma wash secondary branch**: Lisvus `L2PcInstance.onDieUpdateKarma` (used only when delevel is disabled) computes `round(BaseKarmaLost * level * (level / 100))`, where `level / 100` is integer division (0 for C4 levels 1..78) and default `BaseKarmaLost=0`; effective loss in the C4 range is 0 and L2Solo does not model that branch.

## 4. f64-tested-only items

The following rules are classified `tested-only` because their runtime paths use f64 and/or floating-point transcendental operations. Oracle vectors pin expected values and rounding ties; they are not bit-level floating-point proofs:

- `exp.acquired_exp`: f64 level^2 * coefficient; fractional coefficients can produce values such as 2103.000000000276 before the runtime share rounding.
- `exp.strong_type_reward`: f64 coefficient product times integer maxHpMul.
- `exp.level_gap_factor`: JS `Math.pow(5/6, gap-5)` versus Rust `powf`; regeneration with a different Node major can differ in the last bits (use Node v22.23.0 for `--check`).
- `exp.overhit_bonus`: f64 division for the ratio and Math.round ties; eligibility flag and non-finite input guards are tested-only.
- `exp.kill_pipeline_rounding`, `exp.party_bonus_table`, `exp.party_valid_cutoff`, `exp.party_shares`: f64 weights/cutoff divisions and Math.round; non-finite inputs differ between JS propagation and Rust bounded conversion.
- `death.level_interval_rounding`: the rounding formula is proven by `C4Lean.Proofs.death_exp_loss_spec`; the `death_level_interval` max-level selection helper is modelled in C4Spec/DeathPenalty.lean but has no refinement proof to the Rust implementation yet, so it is tested-only; maxLevel=1 makes JS throw/NaN while Rust returns 0. All normal C4 levels 1..78 x normal/quartered match exactly (156/156).
- `death.lucky_protection` and `death.no_penalty_contexts`: the C4Spec/DeathPenalty.lean predicates and proofs are complete and audited, but the Rust predicate helpers have no Aeneas refinement and are oracle-tested; runtime context wiring (G-03) remains the primary discrepancy.
- `quest.reward_scaling`: f64 rates/expMul and rounding; integer step inputs are covered by vectors and representative Q rows (Q303, Q213, Q1002, Q1003).
- `quest.adena_scaling`: f64 rate product `preset * numberOr(questAdenaRate ?? questRewardRate, 1)` and `floor(authoredAdena * rate)`. C4Spec/Quest.lean proves the exact-rational floor bounds and fallback/override laws; runtime vectors are cross-checked against real `ProgressionRates.profile().questAdena` and the Q303/Q257 tests pin 30000/33000/1000/20000.
- `rates.progression_profile`: f64 per-path rate composition with JS `numberOr`/nullish fallbacks. Vectors are cross-checked against real `ProgressionRates.profile()` for preset, every override, sp/spoil/quest fallbacks, epicDrop independence and invalid values; no Lean model.
- `rates.preset_normalization`: string mapping only (no f64 proof claim); vectors compare real `normalizePreset` with the documented native xN parser extension and record `currentL2SoloBehavior`.
- `resurrect.restore_percent`: f64 WIT scaling and clamp/floor behavior; oracle vectors include an independent exact-rational cross-check.

`death.exp_loss_brackets` and `death.quarter_penalty` are marked `proven` (existing `crates/l2-c4-rules-lean/C4Lean/Proofs.lean` theorems `C4Lean.Proofs.death_exp_loss_bps_spec` and `C4Lean.Proofs.death_exp_loss_spec`, with `C4Lean/CheckAxioms.lean` axiom audit). C4Spec/DeathPenalty.lean and its proof/audit modules (part of the 266 spec theorem audits) also cover brackets, quartering, interval selection and Lucky/no-penalty predicates. Both Lean crates are build/audit clean with only standard axioms and no sorry/admit; C4Refinement/DeathPenalty.lean refines the extracted `death_exp_loss_bps` and `death_exp_loss` functions to C4Spec (9 refinement theorem audits total).

C4Spec clean-room rational/integer models for Progression, Rewards, Party, DeathPenalty, Resurrect, Quest, Karma and Pvp are proven and audited; C4Refinement/Progression.lean and C4Refinement/DeathPenalty.lean refine the extracted Rust progression and death-penalty functions (9 theorem audits). Rewards, Party, Resurrect, Quest, Karma and Pvp have no generated Aeneas implementation and remain oracle-tested scope for runtime f64/caller behavior. The D1 slice adds `progression.max_level`, `progression.exp_cap_award`, `progression.level_resolution` (C4Spec/Progression + ProgressionLean + C4Refinement) and `servitor.exp_penalty` (C4Lean.Proofs.servitor_exp_penalty_spec) as `proven`; `karma.exp_wash` and `pvp.kill_tally` gain C4Spec proofs but stay `tested-only` because their runtime counters/callers have no Aeneas bridge.

## 5. What matched cleanly

- `calc_acquired_exp` pure core matches `Formulas.calcAcquiredExp` (`level^2 * coefficient`) for all vector cases including fraction coefficients; the mismatch is in the hot runtime Strong Type multiplier (G-02), not the multiplication itself.
- Level-gap factor boundaries (gap 5 -> 1, gap 6 -> 5/6, negative gaps -> 1) match pre-cutover JS and both reference emulators' default 5/6 branch.
- Overhit ratio cap, rounding and `eligible = bonusExp > 0` ordering match pre-cutover JS and both reference emulators; SystemMessage 361 follows the eligible flag.
- Party bonus table (9 entries), squared-level cutoff formula and squared-level shares with Math.round match pre-cutover JS and Lisvus AUTO; runtime party path applies the same order as the solo path.
- Death brackets, quartering in the pure core, Lucky predicate (level <= 4 with skill 194), max-level interval selection and integer rounding match pre-cutover JS for canonical C4 data; the C4 experience table matches Lisvus and Mobius C4 for all 78 levels.
- Quest rate construction (preset x questExpRate/questSpRate falling back to questRewardRate), expMul applying only to EXP, and integer/f64 rounding order match pre-cutover JS for valid presets. Representative Q reward rows match the reference commit values.
- Quest Adena scaling now matches pre-cutover JS: `questAdenaRate = preset * (questAdenaRate ?? questRewardRate)` and `floor(authoredAdena * rate)`. Q303 (1000 authored) gives 1000 at x1/rate1, 30000 at x10/rate3 and 20000 with `questAdenaRate=2.0`; Q257 (1100 authored) gives 33000 at x10/rate3. Vectors are cross-checked against real `ProgressionRates.profile()`, and the C4Spec/Quest floor model is proven.
- Level cap/award/level-resolution vectors match real `ProgressionCap` validation, `applyAward`, `maximumAllowedExperience` and `levelForExperience` for C4 and synthetic sparse tables; the new C4Spec proofs and C4Refinement/Progression theorems cover the integer models. Over-cap award behaviour is recorded as an intentional extension with reference vs native vectors.
- Rate-profile vectors match real `ProgressionRates.profile()` (including env preset override, sp/spoil/quest fallbacks, independent epicDrop and invalid-value fallbacks); preset normalization vectors match real `ProgressionRates.normalizePreset` for standard presets and record the G-07 xN extension.
- Karma wash/lost vectors match real `Karma.js`; PvP outcome/tally vectors match real `PvpRules.js` and `Karma.pkKillKarma` (including negative PK counters, negative PK inputs and the 10000 karma cap), with arena suppression and active-siege pk/karma conversion to none transcribing `ReceivedHit.creditKill`.
- The servitor EXP penalty table (all 18 nonzero `expPenalty` skill ids and boundary/unknown ids) matches the pinned Lisvus skill XML rows and `C4RulesNative.servitorExpPenaltyPct` input normalization; it is proven but has no runtime call site yet (G-05).
- The public experience table comparison vectors all report `l2soloMatchesReferences: true` (78/78 levels).

## 6. Parked and out-of-scope notes

- Open issue #302 (cold bot level^2) is parked and does not block the player-core model; the player-core acquired-EXP formula and its hot-runtime Strong Type discrepancy are tracked here independently.
- Issue #295 is referenced by the runtime death code comment for death-context wiring; G-03 records the concrete current mismatch.
- The baseline gap analysis made no changes to Rust code; the confirmed Rust fixes landed in https://github.com/pmbstyle/L2Solo/pull/434. The coverage branch changes verification/c4, the new Lean reference crates, `verification/check-proofs.sh` and the new C4 workflow. The D1 slice (`feat/c4-d1-slice`) on top of it fixes quest Adena scaling in `config.rs`/`quests.rs`/`l2-cold-world-core/rewards.rs`, adds C4Spec Karma/Pvp/Quest Adena proofs, updates registry/vectors/matrix and gap findings, and does not touch the live server, live save database or private archives.
