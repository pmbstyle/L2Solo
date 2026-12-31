# C4 Regression-Protection Matrix

This document is the durable map of how the native Rust L2Solo server is protected
against regressions across every user-facing C4 flow. It is written for the
native server repository (after the M4-5 cutover) and deliberately lists real,
runnable assets rather than aspirational coverage.

Status legend:

- **Covered** — exercised in PR CI (or a documented fast command) with deterministic assertions.
- **Partial** — some paths are covered; known gaps or heavy-only coverage are listed in the cell.
- **RED on baseline** — the regression is reproduced by a failing test on `b20bb0c06` and must turn GREEN with its fix.
- **Gap** — no automated protection yet; tracked in *Known gaps* below.

C4 reference behavior in this document means the public C4 client/world behavior
and the public C4 database references at <https://l2hub.info/c4/>; packet layouts
are cross-checked against the C4 client wire contract. The reference-model coverage
artifacts live under `verification/c4/` (registry, oracle vectors, coverage matrix,
gap report, `reference-divergences.json`, `table-schema-inventory.json`, the Goal v14 Lean-completeness target matrix and handoff pack (`runtime-target-matrix.json`/`.md`, `runtime-target-decisions.json`, `check-runtime-target-matrix.mjs`, `lean-completeness-matrix.json`/`.md`, `lean-to-rust-handoff.json`/`.md`), and the Goal v11–Goal v14 model and vector updates; `readyForRuntime` true, `readyForGoalV14` true, `readyForGoalV15` true; Goal v14 current truth is §7; the D1+D8
coverage-completion and review-fix pass registers the remaining 18 D1 rules and 3 D8 rules (51 D1 / 3 D8 rules; at that point 199 rules / 258 matrix rows, 77 vector files / 4,433 vectors, 321 citations, 1,279 C4Spec audits) and
tracks uncovered runtime paths in issues 341 (Scroll of SP giveSp), 342 (NPC-killer
drop branch), 322 (pet/servitor pipeline), 327/292/298 (quest breadth/partyKillCredit/
clan SP), 333 (Seven Signs festival override) and 332 (PvP kill credit).

## 1. Test tiers and commands

Run everything from the repository root. Every live test uses ephemeral ports, a
throwaway SQLite database, and a freshly spawned server; none touches a running
server or a real save database.

### Tier 0 — live TCP EXP smoke (fast, ~30 s; two live kills dominate the runtime, measured ~31 s on the release build)

```bash
cargo build --release -p l2-server -p l2-base-c4-verifier
npm run smoke:exp
# or directly: ./target/release/l2-base-c4-verifier --ci-smoke --binary target/release/l2-server --suite exp
```

- `l2-base-c4-verifier --ci-smoke --suite exp` boots `target/release/l2-server`
  with a temp INI and temp DB on ephemeral ports, creates two fresh characters,
  and drives the real GameServer protocol through the native Rust wire client.
- It asserts the kill-progression contract:
  - fresh kill: `Die` -> `SystemMessage 0x64 textId 95 [exp, sp]` -> `UserInfo 0x04`
    (new exp/sp) -> full `StatusUpdate 0x0e` (level/exp/sp/vitals/load/stats/cp);
  - level-up kill (seeded 50 EXP): `95` -> `SocialAction(15)` -> `96` ->
    `UserInfo` (level 2, exp 79, sp 2, full Lv2 HP/MP 145/145 and 45/45) ->
    `SkillsList` -> `ExStorageMaxCount` -> full `StatusUpdate`;
  - SQLite `characters.level/exp/sp` at each step;
  - negative control: a logged-in bystander that never attacks keeps 0 EXP/SP and
    receives no EXP message; a fresh character idle before the kill also gets none;
  - relogin persistence after the fresh kill and after level-up;
  - clean stop (stdin quit/EOF; asserts exit code 0 and no SIGTERM/SIGKILL fallback)
    + relaunch on the same database, then relogin persistence.
- Full-refresh `StatusUpdate` rounds fractional vitals while `UserInfo` truncates them;
  the smoke allows a plus/minus one point delta on float HP/MP/CP attributes and
  requires exact `0x01` level, `0x02` exp, `0x0d` sp and the exact Lv2
  145/145 HP and 45/45 MP values on level-up.
- `--json` prints a machine-readable result; `--binary <path>` and
  `--data-dir <path>` allow testing another build/worktree.
- On current develop (kill EXP fix in pmbstyle/L2Solo#419) the tracked smoke and the
  local wire-suite suite are **GREEN**. On the pre-fix baseline `b20bb0c06` they are
  **RED** with `Fresh kill must emit exactly one SystemMessage 95 (earnedExpAndSp), got []`.

The local workspace QA harness `wire-suite` (outside this repository) also carries
the same suite as `exp-and-levels`, plus broader multi-client suites; see Section 6.

### Tier 0b — live TCP party and player-trade smoke (~75 s, multi-client)

```bash
cargo build --release -p l2-server -p l2-base-c4-verifier
npm run smoke:party-trade
# or directly: ./target/release/l2-base-c4-verifier --ci-smoke --binary target/release/l2-server --suite party-trade
```

- `l2-base-c4-verifier --ci-smoke --suite party-trade` boots an isolated server
  with a temp DB and drives seven headless clients through the real C4 protocol.
- Party coverage (TON14/L2Solo#285): two-client invite/accept (`AskForTeamUp` 0x39 ->
  `JoinParty(1)` + `PartySmallWindowAll` excluding self + `PartySmallWindowAdd` +
  `PartyMemberPosition`), decline (`JoinParty(0)`), invite guards, third-member
  join, party chat (Speak type 3 to every member), HUD `PartySmallWindowUpdate`
  after a level change, `PartyMemberPosition` after a move, oust, leader leave
  (leadership transfer with `Delete` + `DeleteAll` + `WindowAll`), leader dismiss
  (0x2d), and logout cleanup/relogin with no party state.
- Party EXP/SP coverage: two level-1 members killing a Gremlin receive 19 EXP /
  1 SP each (party bonus 1.3, equal squared-level shares) with ConsoleText 95,
  UserInfo, StatusUpdate and SQLite rows; negative controls cover an out-of-range
  member (excluded, killer falls back to solo 29/2) and a level-20/level-1
  cutoff pair (only the level-20 member receives the share).
- Party quest credit: both Q258 members receive `QuestList`, the quest item
  sound, the 40th Wolf Pelt and the `cond` 1 -> 2 transition from one wolf kill.
- Player trade coverage (TON14/L2Solo#189): `TradeRequest` -> `SendTradeRequest` (0x5e),
  decline, duplicate/over-count/unknown-object guards, cancel, out-of-range and
  logout cancellation, two-sided add (`TradeOwnAdd` + `TradeUpdate` +
  `TradeOtherAdd`), first-confirm lock, atomic settlement (Adena/potions/
  D-grade shots plus a non-stackable dagger), refreshed `UserInfo`/`ItemsList`/
  load `StatusUpdate` + `TradeDone(1)`, and relogin persistence.
- The smoke is **GREEN** on debug and release builds (measured 74 s release /
  76 s debug under host load; fixed login/teleport/kill sleeps dominate) with
  24 scenario checks plus a clean stdin-quit/EOF shutdown assertion (exit code
  0, no SIGTERM/SIGKILL).
- Trade reference notes: `TradeUpdate` (0x74) follows the C4 reference
  (`count = N` with one row per offered item carrying its remaining quantity);
  aCis/Interlude writes `count = 1` with only the just-added row. A duplicate
  `AddTradeItem` for an object already in the offer is rejected, matching the C4
  `TradeList.addItem` reference (JS bot trade and aCis/Interlude accumulate the
  count instead).

### Tier 1 — PR CI (light, automatic)

`.github/workflows/pr-checks.yml` parallel jobs (`rust-workspace-tests`, `rust-base-game`, `rust-live-smokes`):

1. `rust-workspace-tests`: `l2-base-c4-verifier --ci-guard` (domain static rules and unused-dependency audit), `--check-ci-workflows`, `--check-syntax`, `--check-tables --strict`, `cargo test --workspace --locked` (unit tests, byte-golden packet tests, protocol/persistence/DST harnesses, live-`WorldStore` SQLite `EXPLAIN` schema guard, C4 parity-vector consumers `crates/l2-server/tests/c4_parity_vectors.rs` & `crates/l2-server/tests/c4_reference_vectors.rs`, and live subprocess integration tests `crates/l2-server/tests/integration_e2e.rs`), and diff-scoped `l2-base-c4-verifier --clippy-diff`.
2. `rust-base-game`: 13-bot-crate tree exclusion checks, `cargo test -p l2-server --no-default-features --lib --bins --tests --locked`, and `l2-base-c4-verifier --selftest`.
3. `rust-live-smokes`: `cargo build --release -p l2-server -p l2-base-c4-verifier --locked` (16-CGU smoke profile), binary sanity check, and concurrent native Rust `l2-base-c4-verifier --ci-smoke --suite {exp,party-trade,no-bots}` runs.

`.github/workflows/c4-verification.yml` `c4-spec` is the reference-model gate: spec/no-sorry/axiom audit, oracle-vector and citation drift, coverage/registry closure, `check-reference-status.mjs --check`/`--selftest`, the runtime target matrix drift guard `check-runtime-target-matrix.mjs --check`/`--selftest` (123 cases), the reference-status guard `check-reference-status.mjs --check`/`--selftest` (52 cases), and the read-only D2 data baseline plus D2-11 reconciliation audit; `c4-refinement` builds and audits the bridge. Runtime/parity work that depends on a frozen target (for example death/party v2.1, pet, SA, manor, R-D3a shield/magic-resist) follows the final target matrix and keeps the documented mismatch/runtime-equivalence obligation state.

`.github/workflows/launcher.yml` runs launcher, runtime and UI tests on Linux,
Windows and macOS for launcher/packaging paths. `.github/workflows/release.yml`
re-runs workspace tests and the native release build for releases.

Representative targeted commands for local iteration:

```bash
cargo test -p l2-server --test c4_parity_vectors
cargo test -p l2-server --test c4_reference_vectors
cargo test -p l2-server --test integration_e2e
cargo test -p l2-c4-protocol
cargo test -p l2-persist-core
cargo test -p l2-cold-world-core -p l2-hot-combat-core -p l2-c4-rules-core
./target/release/l2-base-c4-verifier --ci-smoke --binary target/release/l2-server --suite exp --json
./target/release/l2-base-c4-verifier --ci-smoke --binary target/release/l2-server --suite party-trade --json
```

### Tier 2 — heavy / QA-nightly (full-workspace tooling; not shipped in this repository)

These are run on demand in the full L2Solo workspace when touching the living
world, economy, bot population or sieges, and before landing broad waves. The
commands and helpers below live in the workspace QA harness outside this repository
and are not available in a public clone; they are listed only to show where
multi-hour coverage lives. Respect the host RAM ceiling (750–1000 bots healthy on
a 13 GiB host) and the workspace heavy-run lock.

- Accelerated worlds: `world-accelerate` (isolated accelerated world, default
  ports 22106/27777/28088) and `world-status` (12-system health report: stuck bots,
  raids, sieges, profession progression, market/trade telemetry).
- Deterministic cold-world simulation: `world-simulation --verify-determinism`.
- Parallel worktree shards / deep soak: `l2qa` (`shards`/`run`, 8-way shards on the
  cloud QA VM) and `l2qa-deep-soak` (deep soak + SIGKILL crash recovery over a
  seeded accelerated world).
- Full multi-client wire sweep in the local workspace `wire-suite` (all suites).

## 2. Coverage matrix

Columns: **Unit / Golden** (Rust unit tests and byte-golden fixtures),
**Protocol / Wire** (decoder/encoder and framing tests), **Live TCP** (single client
against a spawned server), **Multi-client E2E** (two or more live clients),
**Accelerated world** (full-workspace QA tooling outside this repository; see
Tier 2), **JS / C4 parity** (reference vectors/goldens and C4 rules), **Status**.

| Flow | Unit / Golden | Protocol / Wire | Live TCP | Multi-client E2E | Accelerated world | JS / C4 parity | Status |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Auth, character lobby, enter world, relogin | `auth_and_enter_golden.json`; `mod.rs` lifecycle/char-create tests; `non_auto_create_rejects_unknown_account...` | `proptest_protocol.rs` (auth + 97 game opcodes); `paperdoll_and_entity_packet_builders_match_c4_wire_layouts` | `live_auth_and_enter_flow_matches_golden...`; `full_player_lifecycle_walk_speak_action_aoi_and_logout_over_tcp`; `--suite exp` create/login/enter/relogin | `auth_to_game_handoff_and_two_client_aoi_over_live_subprocess` | — | `auth_and_enter_golden.json` from JS reference; local wire-suite `auth-and-enter` | Covered |
| Movement, actions, NPC dialog, teleport | `request_wiring_tests.rs` walk/run; `teleport.rs` gatekeeper/cruma tests incl. Tiramisa (7429) free Elven Ruins exit; `npc_dialog.rs` click/bypass/HTML tests | Protocol movement/action decoders; `proptest_protocol.rs` | `live_walk_run_movement...`; `live_gatekeeper_teleport_over_tcp`; `live_dead_actor_action_use...` | Local wire-suite auth/quests/siege flows | `bot_movement_dedupes_legs...`; world-accelerate bot movement | `game_clock_night_windows_match_js_game_time`; local wire golden compare | Covered |
| Inventory, equipment, ground items | `items.rs` equip/stats/hp-condition tests; `ground_items.rs`; `inventory_ground_golden.json` | `proptest_protocol.rs` item/action decoders; item wire layout tests | `live_inventory_ground_drop_peer_aoi_and_pickup...`; `live_simple_wired_requests...` | Local wire-suite `inventory-ground` (drop peer AoI + pickup) | Cold-world bot equipment/gear planning unit suites (`l2-bot-economy-core`, `l2-bot-ai-core`) | `inventory_ground_golden.json` and C4 packet layouts | Covered |
| NPC shop, warehouse, private stores | `shop.rs` buy/sell; `warehouse.rs`; `private_store.rs` sell lifecycle; bot merchant store-title consistency across restart; `store_and_warehouse_golden.json` | `proptest_protocol.rs` purchase/sell/private-store/warehouse decoders | `live_store_and_warehouse_matches_golden_over_tcp`; `wilford_greeting...` | Local wire-suite `store-and-warehouse` (seller/buyer/far buyer) | Market/trade bot unit suites (`l2-trade-core`, `l2-bot-economy-core`) | `store_and_warehouse_golden.json`; parity vectors for NPC buy floor; `c4_reference_vectors.rs`: Adena/stack/warehouse conservation + fee vectors on `l2-economy-verified` (Lean-proven) | Covered (private stores + warehouse conservation; direct player trade is covered in its own row) |
| Player-to-player direct trade | `persistence.rs` `settle_player_trade` unit tests (same-item stack netting, non-stackable row move, weight limit incl. outgoing release, slot cap incl. equipped rows, stack overflow, duplicate-stackable-row merge, ItemChanged on delete/reduce/equip/enchant, mid-transaction rollback via injected trigger, invalid specs, empty swap) + atomic I/O; `l2-c4-protocol` `SendTradeRequest`/`TradeStart`/`TradeOwnAdd`/`TradeOtherAdd`/`TradeUpdate`/`TradeDone` layout tests | `TradeRequest` (0x15), `AddTradeItem` (0x16), `TradeDone` (0x17), `AnswerTradeRequest` (0x44) decoders | `l2-base-c4-verifier --ci-smoke --suite party-trade` (request/decline/add guards/cancel/out-of-range/logout/settle/relogin); `live_trade_request_escrow_settlement_and_cancel_over_tcp` | Local live multi-client smoke (two clients) | Bot trade meetings remain covered in accelerated worlds | C4 reference: `SendTradeRequest` (0x5e) carries the sender object id, `AnswerTradeRequest` is client opcode 0x44, `TradeUpdate` (0x74) sends count + all offered rows, duplicate offered object ids are rejected (`TradeList.addItem`); aCis/Interlude differences documented in the Tier 0b trade reference notes | Covered (player-to-player); bot-target escrow trade is a separate follow-up |
| Skills, cooldowns, shortcuts, macros | `skills.rs` cast/MP/reuse/damage/kill, C4 blow land/damage (`blow_skills.rs`: behind/front/DEX/blowRateMul, shield, misses), active-skill weapon/shield/charge/standing/HP%/item requirements and sonic/force `ChargeLifecycle` (`skill_requirements.rs`), toggle lifecycle/drains/Relax/Fake Death/equipment sync (`toggle_skills.rs`), createItem 323/324 (Crystal: A-Grade -> 450 Mithril Arrows; Crystal: S Grade -> 650 Shining Arrows) with mid-cast material re-check, reagent validation/consumption (Mana Regeneration 1047 Spirit Ore 3031), drain/cast CP ordering, Cleanse; `skills_list.rs`; `macros.rs`; `combat_magic_golden.json` | `proptest_protocol.rs` skill/shortcut/macro decoders; `combat_skills_tests` (17 tests: blow, requirements, charges, toggles, Fake Death vs NPC/aggro/social assist, Silent Move aggro sweep, gear sync, createItem, basic-action gates) | `live_skills_list_armor_sets_cool_time_and_shortcuts_over_tcp`; `live_macros_persist...`; `player_casts_wind_strike...` | Local wire-suite `combat-and-skills` (melee + Wind Strike) | Cold combat skill authority/selection unit suites | C4 skill formulas in `l2-c4-rules-core`/`l2-skills-core`; `combat_magic_golden.json`; blow JS-formula unit vectors | Covered (remaining Lethal Blow/Shot and effect-ordering gaps tracked in TON14/L2Solo#293) |
| Buffs, effects, stats, caps | `effects.rs` self-buff/expiry, C4 effect land roll/resistance (trait resist/vulnerability + CON/MEN/WIT), DoT/HoT/MP tick clocks, Sleep wake-on-damage, Cleanse, Arcane Chaos multi_debuff stack slot; `l2-hot-combat-core` impairment split (physicalMute blocks physical skills, not auto-attacks); `stat_sources.rs` passives, armor sets, item skills, grade penalty; `admin.rs` full buff; `packets.rs` stats/movement; `stats_regression_tests.rs` (C4 revitalize regen curve + CON/MEN + grade penalty, seated/moving/idle state multipliers with FLAG_SEATED and movement-conditioned passives 148/171/225/1297, active-effect conditional stats 292 threshold/persistence/expiry, Weight Penalty 4270 thresholds/EtcStatus/action guards/mid-leg speed/cast interrupt/pickup+trash load changes); `l2-stat-core` `player_regen_tick_amounts` + `rest_regen` refactor; `l2-hot-world-core` regen state multiplier tests | `proptest_protocol.rs` response encoders (incl. abnormal/short-buff) | `live_summon_buff_stance_matches_golden_over_tcp`; `self_buff_updates_stats...`; `stats_regression_tests` live multi-client pickup/equip/trash flows; `combat.rs` physicalMute vs auto-attack; `skills.rs` poison land/DoT, stun NPC suspend/resume, drain 0-CP vs full-CP, Cleanse maxLevel, 1047 Spirit Ore validation/consumption; `serialize_restore_keeps_conditional_bool_and_periodic_fields` (conditional + bool + DoT fields round-trip) | Local wire-suite `summon-buff-stance` | — | `c4_parity_vectors.rs`: caps/brackets, combat stat/damage/hit/crit, shield, weight-penalty grade/regen/run-speed/block vectors; `c4_reference_vectors.rs`: full 6×99 base-stat bonus tables, enchant scaling/chances, weight-penalty thresholds (C4 reference layer, non-JS); 292 conditional block from `l2-skills-core` rule data; effect-land levelDepend/resist and DoT-damage vectors pinned in unit tests (remaining hot-server effect gaps tracked in TON14/L2Solo#293) | Covered (caps/combat/base-stat tables/enchant scaling/regen/posture/conditional effects/weight penalty); f64 wrappers tested-only; clan-hall and castle recovery rate multipliers descoped (follow-up); effects covered by unit tests |
| Combat, death, respawn, PvP | `combat.rs` lethal/decay/respawn/CP tests + town-guard karma engagement + TON14/L2Solo#274 player-death C4 bracket penalty, Lucky exemption, PK drop and karma-wash tests; `death.rs` real-request tests for 1016 WIT-scaled resurrection, 2014/2049/2062 raw-power scrolls with reagent consumption and missing-scroll rejection, `character_death_experience` persistence, and RestartPoint pending-restoration clear (mass 1254/pet 2179 explicitly rejected); Fake Death ends NPC fights and blocks queued/forced NPC damage (`combat_skills_tests::fake_death_ends_npc_fight_and_blocks_npc_damage`); `skills.rs` corpse-mob target rejection (players/bots/self/player corpses/dead summons and pets) and corpse consume/DeleteObject tests; `summon.rs` fresh-summon NpcInfo run state/spawn flag/move-speed ratio golden; `bot_visibility.rs` PvP flag/15 s expiry (incl. clan-war attacks), PK+karma tally persistence, peace-zone refusal (melee + enemy skill), HP-threshold refresh preserving an active flag; `l2-c4-rules-core::pvp` kill-outcome/karma vectors; `l2-world-data::zones` containment; `combat_melee_golden.json`; `combat_magic_golden.json` | `proptest_protocol.rs`; attack/skill response encoders; `UserInfo`/`CharInfo`/`RelationChanged` PvP-flag fields | `player_selects_and_kills_gremlin_over_tcp...`; `live_dead_actor_action_use...`; `--suite exp` kills; `live_death_penalty_persists_and_restart_point_clears_entitlement_over_tcp`; `--suite death-quest` (death penalty, Oracle 1016 WIT restore, RestartPoint, overhit 361); `living_world_bots_visible...` (in-town Say2 refusal on a bot target; out-of-town bot Ctrl-attack + self `UserInfo` PvP flag) | Local wire-suite `combat-and-skills`; live bot kill-tally/RelationChanged/expiry flow and full bot-population PvP TCP remain outside PR CI; two-client PvP flows are not in PR CI | Bot retaliation/revive and AoI unit tests; accelerated worlds | `c4_parity_vectors.rs`: melee/blow/magic damage, hit chance, crit roll, shield, death-link/fatal/lethal/drain/heal; `c4_reference_vectors.rs`: death EXP rate brackets + exact interval/rounding model over all 78 levels × {normal, quarter}, including 8 exact .5 ties (C4 reference, canonical brackets per latest pre-cutover JS); Lean proofs in `l2-c4-rules-lean` pin the exact `loss = (interval*2*bps + 10000) / 20000` value; JS `PvpRules`/`Karma` vectors in `l2-c4-rules-core::pvp`; `exp.deathLoss`/`karma.*`/`pkDrop.*` vectors in `c4_parity_vectors.rs` (C4 10/7/4 brackets + quarter + maxLevel clamps) | Covered (PvE + death EXP formula/rounding + death penalty/PK drop/resurrection + bot PvP flag/peace-zone refusal + corpse-summon target/consume and fresh-summon NpcInfo); multi-client PvP partial; live integration_e2e covers in-town Say2 refusal and out-of-town bot Ctrl-attack/PvP flag, while live bot kill-tally/RelationChanged/expiry and full bot-population PvP TCP remain out of CI |
| NPC aggro, social aggro, spawn grace | `combat.rs` 1 Hz aggro sweep, 10 s spawn grace, Silent Move toggle (`toggle_skills::is_silent_moving` plus bool/numeric `silentMoving` effects)/raid-boss/town-guard rules, fake-dead actors excluded from auto-aggro and social-assist candidate selection, same-clan social assist with range/Z controls, 1000u town guards engaging red-name (karma > 0) players; `npc_world.rs` C4 aggro-range/clan/town-guard flags; `l2-hot-world-core::sweep_aggro` vectors | `combat_skills_tests` (`silent_move_toggle_suppresses_aggro_sweep`, `fake_death_excludes_aggro_and_social_aggro`) | `living_world_bots_visible...` (out-of-town bot target) + local isolated TCP: hostile NPC auto-aggros an idle player after the 10 s spawn grace; safe-spot negative control | — | — | JS `NpcAggro`/`NpcAggroRange`/`SocialAggro`/`TownGuard` constants (500 default, ±400 Z aggro, ±600 Z assist, 10 s grace, 1000u guard radius) | Covered (unit + local live TCP; live aggro check not yet in PR CI) |
| NPC templates, Grand Boss overlay, Strong Type | `data_loader.rs` `loads_grand_boss_overlay_templates_and_replaces_placeholders` (all 12 overlay rows vs `npcs.json` placeholders, 3,808 template count, Strong Type 1.0); `data_content_regressions.rs` `grand_boss_overlay_data_replaces_placeholders_and_preserves_public_provenance` (public Lisvus SHA anchors, placeholder replacement, unmodeled sections, zero Strong Type bindings); `combat.rs` `grand_boss_overlay_spawn_uses_overlay_hp_and_raid_flags` and `grand_boss_overlay_kill_rewards_use_overlay_exp_and_sp_without_double_scale`; `npc-strong-type-hp.json` audit | — | — | — | — | `oracle-vectors/npc-template-content.json` (19 vectors: 12 overlay-row checks plus 7 audit vectors for the data anchor, 420 public Lisvus `npc.sql` comparisons, load-order replacement, Strong Type non-application, pre-cutover RaidBossBalance 0.75 residual, reward basis and unmodeled sections); `oracle-vectors/npc-strong-type-hp.json` (588 NPC audit) | Covered (Grand Boss overlay templates/stats/EXP/SP + Strong Type max HP); overlay skills/AI/flags/race and D4 minion/spawn/respawn runtime, and the RaidBossBalance 0.75 policy (issue 335), remain recorded gaps |
| Loot, drops, spoil, adena | `ground_items.rs` player drop/pickup/eviction; `kill_rewards.rs` normal drops/Adena/quest credit; `spoil_sweep.rs` Spoil/Spoil Festival/Spoil Crush marking, Sweep inventory award with recorded killer-level Deep Blue context, 30 s spoiled corpse + `Die` sweepable flag, wrong-spoiler/unspoiled/killer-level negatives; `l2-cold-world-core` drop/spoil rate units and progression/loot tests | `proptest_protocol.rs` item/ground packets | `live_inventory_ground_drop_peer_aoi_and_pickup...` (player drop); Spoil/Sweep is unit-tested only so far | Local wire-suite `inventory-ground` | Accelerated-world `market_trades`/drop telemetry via world-health | `c4_parity_vectors.rs`: drop group rates, base chance, selection weight, expected amount; JS `SpoilSweep`/`ProgressionRates.rollSpoilGroup` semantics | Partial — player ground drops + normal monster drops/quest credit covered; Spoil/Sweeper flow unit-tested (live TCP pending) |
| EXP/SP and levels | `l2-cold-world-core` `mob_experience_rewards`/`solo_kill_experience`/`kill_base_rewards`/`scale_kill_reward`/`quest_reward_experience`/`quest_rates`/`resolve_overhit`; `quests.rs` quest rate/preset/expMul scaling + C4 LevelUp sequence (skills, fillupVitals, SocialAction 15, ConsoleText 96, SkillsList, ex-storage, StatusUpdate); `combat.rs` overhit kill bonus + SystemMessage 361 + karma wash on accepted EXP; `l2-party-core` `party_bonus`/`valid_member_indexes`/`shares_for_levels`/`scale_share` (18 tests); `party_rewards.rs` unit tests (3-member bonus/non-leader killer, dead/offline exclusion, level-cutoff, member `expMul`, level cap, level-up sequence, overhit bonus + SystemMessage 361, per-member karma wash); `c4_parity_vectors.rs` (gap, acquired base, table boundaries, solo kill rates, progression cap, party cutoff, overhit, questReward, caps) | `encode_console_text`/`user_info`/`status_update` covered by protocol tests + parity | `--suite exp` (fresh kill, level-up, DB, relogin, restart, bystander negative control); `--suite death-quest` (overhit 361 + bonus, Q303 scaling + Level 15); `--suite party-trade` (party split 19/1 each, out-of-range and level-cutoff negative controls) | Local wire-suite `exp-and-levels` (same contract + restart) | — | JS-reference vectors for gap factor, `level^2 * mod`, solo rate ordering, level thresholds, soloKill rates, ProgressionCap applyAward/clampLevel, party bonus/cutoff/shares, `exp.overhit`, `exp.questReward`, `karma.*`; C4 reference caps/death brackets. All consumed in `c4_parity_vectors.rs` | Covered — kill EXP (https://github.com/pmbstyle/L2Solo/pull/419), overhit/karma (https://github.com/TON14/L2Solo/issues/286) and quest EXP scaling + level-up (https://github.com/TON14/L2Solo/issues/275) tests GREEN; party split/shares consumed; tracked smokes pin the kill-x1/level-up and party contracts |
| Party and chat | `l2-party-core` roster state machine (leader promotion/disband, oust, dismiss, max 9) + `party_rewards` eligibility/quest-recipient helpers and reward-split + overhit/karma unit tests; `l2-bot-party-core` (82 tests: composition, cutoff, loot/PvP, raid rules); bot party unit suites | `AskForTeamUp` (0x29/0x39), `AnswerForTeamUp` (0x2a/0x3a), `DismissParty` (0x2b), `OustPartyMember` (0x2c), `RequestDismissParty` (0x2d), `PartySmallWindowAll/Add/Delete/DeleteAll/Update`, `PartyMemberPosition`, `Speak` party channel decoders/layouts | `full_player_lifecycle...` (mod.rs) speak/whisper; `live_party_invite_hud_chat_oust_and_leader_flow_over_tcp`; `--suite party-trade` (invite/answer/decline/oust/leader-leave/dismiss/chat/HUD/position/relogin cleanup) | Local wire-suite `party-clan-chat` (whisper, clan create/invite/chat) | Hot-party/background-party accelerated worlds | JS party cutoff/bonus/share vectors consumed by `l2-party-core`; C4 party window/leave/leader-change packet flow verified against the C4 protocol reference | Covered (player parties); bot companions (`follow`/`assist`/`loot` with a player leader) are a separate living-world follow-up |
| Craft and manufacture | `craft.rs` recipe book/preview/craft/guards; `craft_manufacture_golden.json` | `proptest_protocol.rs` recipe/manufacture decoders | `live_craft_manufacture_flow_matches_golden_over_tcp` | Local wire-suite `craft-manufacture` | Dwarf profession/crafting economy units; accelerated-world crafting telemetry | `craft_manufacture_golden.json` from JS reference | Covered |
| Enchant and crystallize | `enchant.rs` success/fail/blessed/break/stat/equipped; `enchant_golden.json`; `l2-economy-verified` `apply_enchant` unit tests | `proptest_protocol.rs` enchant/choose-item decoders | `live_enchant_flow_matches_golden_over_tcp` | Local wire-suite `enchant` | Bot economy/enchant units | `enchant_golden.json`; C4 enchant chance vectors in caps; `c4_reference_vectors.rs`: enchant chance, scaling and safe/blessed/break state transitions (Lean-proven `apply_enchant_spec`) | Covered (enchant + safe/blessed/break state core); crystallize gap |
| Quests and dialogs | `quests.rs` Q258 accept/list/persist/abort + TON14/L2Solo#275 EXP/SP rate/preset/expMul scaling, effective-cap clamp, over-cap preservation, and Level 15 LevelUp skill/vital/packet tests; generic `onAttack`/`onSkillSee`/`onSummonDeath` hook dispatch + damage-path call-site tests; `quests_and_dialogs_golden.json`; `l2-quest-core` (first/second profession scripts plus 6 C4 reward regressions in `tests/quest_reward_regressions.rs`) | `proptest_protocol.rs` quest/HTML decoders | `live_quests_and_dialogs_matches_golden_over_tcp`; `q303_quest_reward_scaling_and_levelup_over_request_packets`; `--suite death-quest` Q303 turn-in | Local wire-suite `quests-and-dialogs` | Bot quest/leveling route units and accelerated worlds | `quests_and_dialogs_golden.json`; profession maps vectors; `exp.questReward` vectors (profile resolution + scaled awards) | Partial — Q258 + reward scaling/level-up + profession plans + dialogs + kill-adjacent hook plumbing covered; scripted/second-profession reward tables are fixed and unit-tested but have no native runtime adapter yet; second-profession/clan quest runtimes and the full C4 quest catalog are follow-ups; party kill credit is covered via `party_rewards::party_quest_recipients` (the `partyKillCredit` quarantine flag is tracked in https://github.com/TON14/L2Solo/issues/298) |
| Clan, clan war, clan hall | `clan.rs` helpers; `live_clan_info_crest_power_title_and_oust_over_tcp`; `l2-clan-core` (47 tests: roster, strategy, contracts, sieges); `stats_regression_tests.rs` (UserInfo/CharInfo clan id/crest/ally/ally-crest/large-crest/privileges/relation, crest-upload refresh, active-siege relation bits for attacker/defender/leader/spectator inside/outside battlefield and inactive siege, viewer-dependent RelationChanged ally/enemy + auto-attackable bits) | `proptest_protocol.rs` pledge/clan packets; UserInfo/CharInfo/RelationChanged wire-layout tests | Clan info/crest/power/title/oust; local wire-suite clan create/invite/chat | Local wire-suite `party-clan-chat` (clan create/invite/chat) | Accelerated-world clan formation, wars and sieges; `world-status` siege telemetry | `l2-clan-core` parity units; pre-cutover JS UserInfo/CharInfo/PledgeHelpers and Siege/Runtime relation semantics covered by the regression tests | Partial — live creation/info/crest/relation packets covered; heavy clan war/clan hall paths rely on accelerated worlds |
| Admin panel and `.admin` bypasses | `admin.rs` (10 tests: set-level, change-class, adena, teleport, shop, full buff, effects/vitals preservation); `admin_bypass_short_arguments_do_not_panic` | `proptest_protocol.rs`; bypass link validation tests | `live_admin_panel_tcp_flow_persists_level_class_adena_and_teleport` | Local wire-suite `auth-and-enter`/`store-and-warehouse` admin helpers | — | JS `levelStatusParams` order mirrored by `send_full_status_update`; parity caps cover admin-used clamps | Covered |
| Bots, AoI and bot interactions | `bot_visibility.rs` (AoI, retaliation, movement, magic, trades, whispers, party invites, neutral-attack gating on Ctrl/hostile relation, promoted hot-bot class-state refresh); `aoi.rs`/`combat.rs` 1200u vertical Z-delta NPC visibility test (underground catacomb mob hidden from surface player, surface positive control); `living_world.rs` seed/profession tests plus cold bot level-gap EXP applied once and AFK/restored-merchant cold-hunt guards; `l2-bot-population-core` / `l2-bot-policy-core` suites | `proptest_protocol.rs`; CharInfo/DeleteOb AoI encoders | `living_world_bots_visible_in_aoi_and_targetable_over_live_subprocess` | `auth_to_game_handoff_and_two_client_aoi...`; local wire-suite `inventory-ground` peer AoI | Accelerated worlds with 62/124/496-bot cohorts; `world-status` | JS bot role/class progression parity units (`profession_plan_matches_js_class_progression`, `profession_roles_match_js_bot_roles`); bot-world regression wave merged in pmbstyle/L2Solo#421 | Covered (AoI/visibility/interactions); economy/behavior heavy-only |
| Living world, professions, sieges, Seven Signs | `living_world.rs` (profession plan/roles, cold level-gap EXP once, AFK/restored merchants do not cold-hunt, merchant-title consistency); `l2-clan-core`, `l2-siege-core`, `l2-cold-resolver-core`, `l2-bot-*` unit suites; `ssq_status_pages_match_js_golden_bytes` | `proptest_protocol.rs`; SSQ/pledge packet encoders | `live_gatekeeper...`; local wire-suite `seven-signs` + `siege-and-trade-wire` | Local wire-suite `seven-signs`, `siege-and-trade-wire` | `world-accelerate` (adaptive preload, 7-castle/3-challenger runs), `world-status`, `l2qa-deep-soak` | `professions` parity vectors (second/third class maps); `ssq_status_pages_match_js_golden_bytes` | Partial — heavy/accelerated coverage; hot/cold bot fixes merged in pmbstyle/L2Solo#421; not per-PR |
| Persistence, restart, crash recovery | `persistence.rs` (25 tests: WAL/hot flush, items, quests, `character_death_experience` apply/duplicate/restore/clear + downward level boundary, effects); `l2-persist-core/tests/proptest_persist.rs` (7 properties) | `proptest_persist.rs`; DB-open/close tests | `integration_e2e.rs` clean shutdown, SIGKILL recovery, stdin EOF; `--suite exp` clean restart | `clean_shutdown_and_restart_persists_characters_items_and_moved_position`; `sigkill_crash_recovery...` | `l2qa-deep-soak` SIGKILL WAL/TCP recovery | DB schema compatible with the JS-era schema (`character_death_experience` matches JS columns); persistence golden rows in integration tests | Covered |
| Protocol robustness, validation, fuzzing | `mod.rs` char-create errors, extreme i32 bounds, protocol version, connection cap; request-wiring guards | `proptest_protocol.rs` (97 opcodes + auth decoders + ciphers + framer + response encoders; `PROPTEST_CASES` scaling) | `live_unimplemented_request_families_return_correct_guards_over_tcp`; `live_simple_wired_requests...` | Local wire-suite auth negative tests | — | — | Covered |
| WorldObserver HTTP and economy telemetry | `observer/tests.rs`; `observer/golden-schemas.json`; `observer/static-data.json` | `proptest_protocol.rs` covers packets, not HTTP | Local wire-suite `observer-contract` (HTTP endpoints, schema fingerprints) | — | `world-status` reads observer snapshots and market/trade telemetry | `observer/golden-schemas.json`; `l2-server` JSON contract tests | Partial — cached/schema tests in PR CI; live HTTP contract exercised by local wire suite |

The D2 coverage completion (feat/c4-cov-d2) adds C4 reference rules/vectors for the remaining D2 discovery areas: inventory slot/weight/pickup and Weight Penalty (`inventory-rules.json`), item flags/bounds/drop metadata/pet guards (`item-rules.json`), shop price resolution and buy guards (`shop-rules.json`), warehouse eligibility (`warehouse-eligibility.json`), trade eligibility/escrow/settlement conservation (`trade-settlement.json`), craft level/limits/manufacture station (`craft.json`), enchant target/chance/safe/outcome/crystal (`enchant-rules.json`), private-store limits/settlement (`store.json`) and ground scatter/instances (`drop-instances.json`). Runtime gaps remain tracked by issue 337 (pet metadata/guards), 338 (pickup conservation), 339 (buy stores/manufacture/multi-sell/clan warehouse), 340 (proven-helper wiring) and 347 (enchant state guards), with D2-11 (canonical item/shop numeric audit, issue 359) and D2-12 (bot-vs-player trade policy deltas, issue 360) recorded as residual policies.

## 3. Parity vectors

The committed fixture `crates/l2-server/tests/fixtures/c4_parity_vectors.json` is
regenerated by `verification/c4/gen-c4-parity-vectors.mjs` from the pre-cutover
JS reference in public git history. `crates/l2-server/tests/c4_parity_vectors.rs`
calls production Rust functions and compares them with the stored vectors; it never
recomputes an expected value with the Rust implementation under test. See
[c4-parity-vectors.md](./c4-parity-vectors.md) for provenance, families,
rounding notes and consumer status.

A second, reference-independent layer lives in
`crates/l2-server/tests/fixtures/c4_reference_vectors.json`, generated by
`verification/c4/gen-c4-reference-vectors.mjs` from public C4 rules/data (not
from the JS reference modules) and consumed by
`crates/l2-server/tests/c4_reference_vectors.rs`. It covers the full base-stat bonus
tables, enchant scaling, death EXP brackets + exact interval/rounding, weight-penalty
thresholds and the Adena/stack/warehouse/enchant conservation core. The base-stat tables
are embedded canonical C4 reference data cross-checked against the reference for all 594
entries (not independently derived); the other families come from independent rule
functions. The authoritative pre-cutover JS reference is `2dc729593^` / `b7df731ac`; the
older `559c85a0b` snapshot predates the C4 death EXP bracket fix (it had the linear
6.5-0.07*level taper), so the C4 reference layer is the arbiter for those rules.

The consumers run in PR CI as part of `cargo test --workspace --locked`:

```bash
cargo test -p l2-server --test c4_parity_vectors
cargo test -p l2-server --test c4_reference_vectors
node verification/c4/gen-c4-parity-vectors.mjs     # regeneration (only when vectors change)
node verification/c4/gen-c4-reference-vectors.mjs  # regeneration (only when vectors change)
```

### C4 Lean reference completeness and regression protection (Goal v14 current truth; Goal v13 and earlier historical snapshots)

Goal v14 completes and maximizes the Lean reference model and the Aeneas bridge without changing Rust runtime, data, live/save or tests; the runtime goal is Goal v15 one-pass clean-core runtime. The Goal v13 reference-perfect baseline is retained: `status: reference-perfect`, 316/316 rules + A1–A11 final, all nine readiness zero fields 0, `referenceProofDebt` 0, `readyForRuntime: true`, `readyForGoalV14: true` (Lean-completeness readiness) and `readyForGoalV15: true` (one-pass clean-core runtime readiness); lead-decided sign-off 3/3 (`policy-boundary`, `A7`, `A10`; no user sign-off). Authority labels: `C4-public` 257 / `C4-internal-canonical` 43 / `L2Solo-policy` 16; target classes: `C4-canonical-public` 257 / `C4-canonical-internal` 43 / `L2Solo-policy` 15 / `configurable` 1; statuses resolved 51 / runtime-handoff 265 / data-handoff 0; confidence high 79 / medium-high 237 / medium 0.

`verification/c4/lean-completeness-matrix.json` classifies 316/316 rules: lean-model-complete 43 / bridgeable-now 5 (all 5 bridged in Goal v14) / runtime-dependent-bridge 252 / policy 16; `pureLeanGapsRemaining` 0; `fakeBridges` 0. Bridges move 22→27 (20→25 proven, 2 runtime-equivalence; 9 refined); all 5 `bridgeable-now` rules are bridged in Goal v14 (`geodata.los`, `prototype.geodata_model`, `summon.servitor_lifecycle`, `stats.vitals_and_load`, `effect.damage_reflection`, component scope where stated). New C4Refinement modules `Reflection.lean` and `Vitals.lean` plus extended `Geodata.lean` LOS theorems carry the bridge: 105 audits across 15 modules (96 / 13 → 105 / 15; 105/105 `#print axioms`, standard axioms only, no `sorry`/`admit`, 0 warnings). C4Spec starts from 5,117 audits and adds 84 persist-all Effects theorems (buff/debuff/toggle/periodic state, remaining expiry, phase, restore order), 67 Pvp/Shots/Economy general invariants (`pvp.kill_tally` outcome partition, `shot.item_grade_compatibility` iff/tables, `shop.castle_tax` exact floor-quotient/quoteChanged), 169 declared model-lean-2 second-wave general invariants (160 rule-mapped — Combat 30, WeaponSets 60, Pet 35, Social 30, Economy 5 — plus 9 helper lemmas): 5,437 C4Spec audits and 5,152 rule theorem claims; 61 modules / 61 proof modules; 3 P3 pure-Lean closures preserved. 10 groups / 273 rule ids (+1 non-RTO residual enchant.stat_scaling#1): `RTO-01..RTO-10` cover 265 runtime-handoff + 8 resolved residual for Goal v15 one-pass clean-core runtime; `verification/c4/lean-to-rust-handoff.json` + `.md` is the handoff pack. Runtime pass order: data/loader → combat/A6 → SA/pet → death/party/Q402/expMul/overhit → weight/shop/clan/etc → Noblesse/Olympiad/Hero → conformance/blocking re-promotion + Aeneas closure. Blocking re-promotion (after runtime alignment, adapter/conformance parity and lead approval): `magic.resist_outcome`, `hit.blow_land`, `magic.success_rate`, `resurrect.mass`, `resurrect.pet` and the other advisory RTO-05/RTO-10 rules.

### C4 reference perfection and regression protection (Goal v13 historical baseline; retained historical evidence; superseded by the Goal v14 current truth above)

Goal v13 closes reference perfection for all 316 rules and A1–A11 (`status: reference-perfect`, `readyForRuntime: true`, `readyForGoalV14: true`; lead-decided sign-off 3/3 `policy-boundary`/`A7`/`A10`, no user sign-off; all nine readiness zero fields 0); it makes no Rust runtime, data or live/save change. `verification/c4/runtime-target-matrix.json` / `.md` (from `runtime-target-decisions.json`) carries authority labels `C4-public` 257 / `C4-internal-canonical` 43 / `L2Solo-policy` 16, target classes `C4-canonical-public` 257 / `C4-canonical-internal` 43 / `L2Solo-policy` 15 / `configurable` 1, statuses resolved 51 / runtime-handoff 265 / data-handoff 0, confidence high 79 / medium-high 237 / medium 0. Full target summary, data closure and commands are in §7; reference detail is in `verification/c4/README.md` and `verification/COVERAGE.md` §8.9.

**Regression surface under Goal v13.** The existing C4 Rust tests are 40/40 unchanged and the existing `c4_parity_vectors` / `c4_reference_vectors` binaries are unchanged; the Rust tests read only non-A6 vectors, so the new A6 target vectors do not break existing tests. The updated four-build target vectors fail the frozen conformance adapter; there are no new semantic findings. Blocking is 75 rules (`hit.blow_land`, `resurrect.mass` and `resurrect.pet` are demoted with crosswalk entries; `magic.success_rate` is demoted per blocking note (vacuous legacy-adapter pass; divergence magic.success_rate#1) alongside advisory `magic.resist_outcome`; data reconciliation vectors are split to `d2-reconciliation.json` under non-blocking `shop.price_resolution`; re-promotion follows the documented policy after runtime alignment and lead approval). Crosswalk 22 entries / 20 explained / 15 explained runtime-lag / 2 unsupported / 0 unapplied; mismatch 18 rules / 129 vectors / 0 new-finding; conformance pass 113 / fail 18 / unsupported 79 / not-executed 106; adapter 4,306 handled / 3,392 supported = 3,263 pass / 129 fail / 914 unsupported; union 3,887/7,428 (52.33%); existing tests 40/40. Oracle vectors 7,428 across 103 files (+43 vs 7,385; 14 data reconciliation vectors in `d2-reconciliation.json` under non-blocking `shop.price_resolution`); citations 549; divergence ledger v2 417 divergences / 224 rules / 29 decisions (all `referenceFinal: true`; `openUnresolvedDivergences` 0; 29 decisions final with Goal v14 runtime wording); D2 data closure 7,849 items (7,838 public + 11 four-build-only), local 6,087 / missing 1,762, 179 recipe + 64 quest ids present in the snapshot, recipe closure 0, D2-11 reconciliation audit; C4Spec 5,117, C4Refinement 96 / 13, claims 4,821; `referenceProofDebt` 0 with 10 runtime-equivalence obligation groups (RTO-01..RTO-10, 273 rule ids = all 265 runtime-handoff rules + 8 resolved rules with residual runtime-equivalence components) for Goal v14 clean-core runtime.

> **Historical Goal v12 snapshot (2026-12-18).** The Goal v12 paragraph below and the Goal v11 paragraph after it are historical snapshots; counts, labels and runtime-handoff wording describe those closures and are superseded by the Goal v14 current truth above.

### C4 reference certainty closure and regression protection (Goal v12 historical snapshot; Goal v10/Goal v11 historical snapshots)

Goal v12 finalizes every reference target: `verification/c4/runtime-target-matrix.json` / `.md` (generated from `runtime-target-decisions.json`) carries 316/316 final rules and A1–A11 with `status: reference-complete`, `semanticUnresolved: 0`, `modelSyncDebt: 0`, `readyForRuntime: true`, `readyForGoalV14: true`. Authority labels: `C4-public` 261 / `C4-internal-canonical` 39 / `L2Solo-policy` 16; target classes: `C4-canonical-public` 261 / `C4-canonical-internal` 39 / `L2Solo-policy` 15 / `configurable` 1; the 36 internal labels are finalized as `C4-internal-canonical`; lead sign-off `policy-boundary`/`A7`/`A10` dated 2026-12-18 (3 items; lead-decided; no user sign-off), with A7 top-level `C4-public`/`resolved` and A10 top-level `L2Solo-policy`/`resolved`; rule-status tallies = resolved 51 / runtime-handoff 263 / data-handoff 2. C4Spec has 5045 audits and 4742 rule theorem claims; C4Refinement has 68 audits across 10 modules (19 bridged rules: 17 proven, 2 partial; 9 refined; 13 post-runtime proof-debt items; 3 pure-Lean bridgeable follow-ups); 102 oracle-vector files / 7385 vectors; 547 citations; 417 divergences across 224 rules and 29 decisions; 377 coverage rows (12 non-rule coverage-boundary rows) / catalog 298/298; depth 316/316. `check-runtime-target-matrix.mjs --check`/`--selftest` and `check-reference-status.mjs --check`/`--selftest` run in `.github/workflows/c4-verification.yml` `c4-spec`; the 79-rule blocking set and the 40 existing C4 tests across 6 binaries stay green; runtime-only lag is 17 mismatch rules / 102 vectors / 0 new-finding with crosswalk 19 entries / 12 explained runtime-lag / 2 unsupported and conformance status 117 pass / 17 fail / 76 unsupported / 106 not-executed, adapter 4,296 handled (58.17%) / 3,416 supported (46.26%) = 3,314 pass / 102 fail / 880 unsupported, union 3,911 / 7,385 = 52.96%. Goal v12 finalizes the 11 former default rows, closes A2–A6, brings Noblesse/Olympiad (all three rules) into C4 scope (`C4-internal-canonical` / `C4-canonical-internal` / `runtime-handoff` #350), finalizes the six Giran Arena rules as an L2Solo-policy non-C4 extension (`runtime-handoff` #332), finalizes the 9+1 policy decisions, and separates formal proof debt and runtime-only lag from reference certainty ahead of the Goal v14 clean-core runtime handoff. See §7 for the full current-truth record.

> **Historical Goal v11 snapshot (2026-12-18).** The paragraph below records the Goal v11 model-sync freeze (5,008 C4Spec audits, 62 refinement audits, 7,343 vectors, 531 citations, authority labels 250/36/10/11/9, sign-off 3/3); it is superseded by the Goal v14 current truth above. The Goal v11 model-sync freeze resolves the three model-sync items and syncs proofs/vectors to that target (`modelSyncDebt` 0; `readyForRuntime` true): C4Spec 5,008 audits (Combat +4, Manor +27), 4,699 rule claims, 102/7,343 oracle vectors, 531 citations, 411/221/29 divergences, 377 coverage rows (12 non-rule coverage-boundary rows) / catalog 298/298, depth 316/316. `check-runtime-target-matrix.mjs --check` / `--selftest` (30 cases) runs in `.github/workflows/c4-verification.yml` `c4-spec` and prevents drift between the matrix, `runtime-target-decisions.json` and the registry/divergences/citations/depth/coverage/conformance sources; `check-reference-status.mjs --check`/`--selftest` (28 cases) keeps blocking/crosswalk/DEC wording consistent. Regression protection for the native runtime stays with the tiers above: the 40 existing C4 tests across 6 binaries (Tier 1 `c4_parity_vectors`, `c4_reference_vectors`, `integration_e2e`, live smokes) and the 79-rule blocking set must stay green; the 17 documented mismatch rules / 102 vectors (0 new-finding) and 19 crosswalk entries (12 explained runtime-lag, 2 unsupported, 0 unapplied) are known runtime parity lag, not new reference findings. Formal proof debt stays 33 items (proof-debt 22 / runtime-dependent 11 / semantic-target 0; 17 bridged = 15 proven + 2 partial; 9 refined; death/party Aeneas refinement deferred to Goal v14 clean-core runtime) tracked separately from runtime lag. `magic.resist_outcome` is demoted from blocking with explicit justification: the frozen adapter still implements JS/native magic damage (resisted 0, ignores magicCritical), so 4/14 goal-v11 target vectors fail as documented runtime lag `magic.resist_outcome#1` (TON14/L2Solo#293), not a new semantic finding; re-promote after the Goal v14 clean-core runtime applies R-D3a-2 and passes 14/14 with zero fail/unsupported plus lead approval. Any test or vector that pins old JS/native parity for a frozen A5/A6 target (manor accounting; shield perfect-block order; magic crit/resist ordering) must be updated together with the model/vector sync and blocking justification, not silently flipped; Goal v11 has already synced C4Spec/Manor (38 order_and_trade vectors), C4Spec/Combat (46 shield-block / 9 physical-skill / 14 magic-resist / 16 magic-formula / 13 rounding vectors) and the renamed definitions/theorems.
## 4. Property and fuzz evaluation

- Already in PR CI: `crates/l2-c4-protocol/tests/proptest_protocol.rs` (6
  property suites: 97 inbound opcodes, auth decoders, Blowfish/XOR ciphers,
  framer chunk-splitting, outbound encoders) and
  `crates/l2-persist-core/tests/proptest_persist.rs` (7 persistence properties).
  Default case count is 256 and `PROPTEST_CASES` scales a longer local campaign.
- The former JavaScript `fast-check` harness targeted the removed JS server tree
  and is no longer a usable gate; no new external JS dependency is added.
- Formula, stat, drop-rate, price and profession invariants are covered by the
  deterministic parity vectors instead of a new property dependency: this keeps
  `Cargo.lock` unchanged and the PR-CI surface small. If an inventory or market
  invariant later needs random exploration, add it to an existing proptest target
  or as bounded vector cases rather than adding a new harness.

## 5. Maintenance rules

1. Every confirmed bug gets a failing regression test **before** its fix: a Rust
   unit/golden test, the live TCP harness, or both for user-visible protocol flows.
2. New user-visible protocol/EXP-level flows belong in the native Rust smoke
   suites under `crates/l2-base-c4-verifier/src/smokes/` (`npm run smoke:*`);
   the local workspace `wire-suite` mirrors them for multi-client sweeps.
3. Regenerate parity vectors only with the generator, and state the reference commit
   and any documented rounding difference in the fixture provenance.
4. Keep PR CI light: new live tests must stay isolated, use ephemeral ports and a
   temp DB, and finish in seconds. Move multi-minute world/soak coverage to Tier 2.
5. Update this matrix when a flow moves between Partial/Gap/Covered.

## 6. Local QA complements

When working inside the full L2Solo workspace, an untracked `wire-suite` harness
(outside this repository) drives multi-client C4 flows over real TCP against an
isolated native server: `auth-and-enter`, `exp-and-levels`, `inventory-ground`,
`combat-and-skills`, `store-and-warehouse`, `party-clan-chat`, `enchant`,
`craft-manufacture`, `summon-buff-stance`, `quests-and-dialogs`,
`siege-and-trade-wire`, `seven-signs` and `observer-contract`, with optional
golden packet record/compare. The accelerated-world, `l2qa`/deep-soak and
`wire-suite` commands named in Tier 2 and the matrix are likewise full-workspace
QA tooling outside this repository. They are intentionally not required for CI;
the native `l2-base-c4-verifier` smoke suites (`npm run smoke:exp`,
`npm run smoke:party-trade`, `npm run smoke:no-bots`) are the portable,
repo-contained CI contract tests. Additional suites (`death-quest`, `echelon2`,
`e2e`, `npc-dialog`) are wired into `package.json` (`npm run smoke:<suite>` and
`npm run smoke:all`) for local verification and are not run in PR CI.

## Known gaps and follow-ups

- **Grand Boss overlay residual surfaces (issue 328 / issue 335)**: the 12 overlay rows now replace the `npcs.json` placeholders for template stats, max HP, hot combat flags, clan metadata and EXP/SP coefficients, with loader/data/combat tests green. Still data-only or unported: overlay `skillRows`/`skillTemplates` (39/11; no native NPC active-skill catalogue, issues 191/192/293), template `grandBoss`/`raidCurse`/`ai`/`traits.race` (12054/12055 undead race mapping is D3a race/undead work), `grandBossOwnerId` and the D4 minion/ambient-spawn/respawn/location encounter runtime, and the pre-cutover `RaidBossBalance` 0.75 policy (Goal v10 A10-09 signed off: default runtime target = raw C4/Lisvus overlay values; optional configurable 0.75 balance flag default off; weakened values recorded in `overlay-raid-balance-pre-cutover-residual`; remaining reference items tracked under issue 335).
- **Aggro / live bot PvP (follow-up
  https://github.com/TON14/L2Solo/issues/296)**: the hot aggro sweep has no
  geodata line-of-sight reader, so LOS is treated as clear (the pre-cutover JS
  engine also returns true while geodata is unloaded); hot bots are not pulled
  by the player-facing aggro sweep (only real players are). Repo-tracked
  `integration_e2e` live coverage now includes the in-town peace-zone Say2
  refusal on a bot target and an out-of-town neutral-bot Ctrl-attack with the
  self PvP flag; still outside PR CI: the live bot kill-tally/RelationChanged/
  expiry flow, a live aggro auto-pull check (the sweep is covered by unit tests
  plus a local isolated live TCP check), and full bot-population PvP TCP.
- **Spoil/Sweeper live coverage**: the Spoil/Sweeper flow (marking, Spoil Crush,
  Spoil Festival radius, Sweep inventory award + recorded killer-level Deep Blue
  context, and 30 s corpse state) is covered by native unit tests; a full live
  TCP Spoil→Sweep scenario is not yet in PR CI. The EXP harness intentionally
  does not require SpawnItem. Limits (tracked in
  https://github.com/TON14/L2Solo/issues/296): the Spoil Festival pAtkSpd debuff
  is not applied because NPC combat does not consume NPC effect modifiers; hot
  bots do not cast real Spoil/Sweep skills, so `NpcDied.autoSweepSpoiledCorpse`
  has no separate hot-bot path (cold bots already roll spoils in
  `l2-cold-world-core`); Spoil Festival recomputes its target list at landing
  around the primary target, and if the primary is no longer spoilable (already
  spoiled) the cast fails with ActionFailed instead of retargeting nearby NPCs,
  while a primary that dies mid-cast cancels the cast.
- **Peace-zone refusal ordering and scope**: permission gates run first — a
  neutral bot without Ctrl/hostile relation is rejected with ActionFailed and
  never reaches the peace-zone check. For a permitted (Ctrl or hostile-relation)
  bot attack/enemy skill the peace-zone check runs next and emits only the
  pre-cutover Say2 refusal (0x4a, "You cannot attack players in a peace zone.")
  before range/approach/cast logic; there is no ActionFailed on peace refusal and
  no attack/approach/packet-side effect. Only playable-bot targets are covered
  (player-vs-player melee is not implemented in native); attacking non-bot NPCs
  is unaffected. Clan-war declarations do not suppress the PvP flag (matching
  `PvpFlag.attack`, which only suppresses Siege.Runtime enemies/arena limits;
  native has no hot-bot siege-enemy classification).
- **Quest hooks**: generic `onAttack`/`onSkillSee`/`onSummonDeath` dispatch and
  their damage/skill/summon call sites are wired and unit-tested with a test
  handler. The consumers (second-profession Q211–Q233, mid/scripted quests, and
  clan-alliance/clan-ambition kill services) are not registered in the native
  runtime yet (follow-up https://github.com/TON14/L2Solo/issues/292); party kill
  credit is wired by `party_rewards::party_quest_recipients` (the `partyKillCredit`
  quarantine flag remains tracked in https://github.com/TON14/L2Solo/issues/298).
- **#427 world-rules integration**: NPC aggro/social assist, Spoil/Sweeper, PvP/peace
  zones and quest hook dispatch are implemented in the rows above and are not
  pending items here (TON14/L2Solo#278, TON14/L2Solo#282 and TON14/L2Solo#283 are
  closed by #427). The combat/skills/effects path integrates with them: the Silent
  Move toggle feeds the aggro sweep through `toggle_skills::is_silent_moving` and
  bool/numeric `silentMoving` effect stats; fake-dead actors are excluded from
  auto-aggro, social-assist and guard candidate selection and cannot start a new
  NPC fight (including raid bosses that see through Silent Move); Spoil/Sweep casts
  share the skill landing dispatch. Remaining follow-ups are the real residuals
  below (world rules: https://github.com/TON14/L2Solo/issues/296 and
  https://github.com/TON14/L2Solo/issues/292).
- **Hot-skill follow-ups** (https://github.com/TON14/L2Solo/issues/293): Lethal Blow 344 / Lethal Shot 343
  `i_death` lethal proc, `damageEffect` packet ordering (native applies damage before
  effect land/resist 158 while C4/JS emits 158 before the hit), blow residuals
  (passive `pCritDamageAdd`, element/race/undead/PvP hit modifiers, situational
  Dagger Focus 356/357 `blowRateMul`, skill-crit rolls), `elementalSeeds`
  requirements (seed skills 1285-1287 are not applied), `clanLeader`/`siegeAttacker`
  cast gates (siege runtime), and the existing PC heal/fear-confusion/shot-consumption/
  DoT-persistence gaps. Fake Death skips direct attack/skill/NPC damage and ends or
  prevents NPC fights, but periodic DoT ticks still reduce HP directly: they bypass
  both CP and the Fake Death damage gate, matching the C4/JS `EffectDamOverTime`
  periodic-tick path; this damage-gate vs DoT divergence is recorded here and in
  https://github.com/TON14/L2Solo/issues/293.
- **Remaining toggle consumers**: `toggle_skills::is_relaxing` is exported for seated
  HP/MP regen (https://github.com/TON14/L2Solo/issues/297; the base regeneration
  work landed in the stats PR) and keeps `#[allow(dead_code)]` until that consumer
  lands; `is_silent_moving` is consumed by the native aggro sweep.
- **C4 data-catalog and content follow-ups (batch 2)**:
  - Cursed Strike (4708) / Cursed Blow (4709) templates, Cursed Man tier
    bindings, and their semantic rules are present, but native NPC skill casting
    and summon actions 1016/1017 are not implemented yet
    (https://github.com/TON14/L2Solo/issues/191).
  - Kat the Cat / Unicorn Boxer level 60-76 templates and 4025 Master Recharge
    bindings are present, but the native runtime has no mana-recharge handler, so
    Master Recharge cannot execute live yet
    (https://github.com/TON14/L2Solo/issues/192).
  - Scripted/second-profession quest reward tables (first-profession 3200 EXP +
    SP, Q003, Q011, Q215, Q216) are fixed and unit-tested, but the native
    `QuestRegistry` only registers declarative beginner/low-level quests
    (https://github.com/TON14/L2Solo/issues/218).
  - Territory spawn sampling in native does not consult geodata; Z is always
    taken from the territory's `max_z`, so the JS geodata-height-band defect has
    no direct counterpart, while ledge/obstacle (`nswe=0`) rejection still needs
    geodata plumbed into initial spawn
    (https://github.com/TON14/L2Solo/issues/197).
  - Respawn timers and peace-zone vertical bounds are covered, but duplicate
    Lesser Giant Scout rows, over/under monster counts and catacomb occupancy need
    reference coordinate verification plus coordinated bot/spot catalogue
    regeneration (removing spawn rows alone shifts spawn ordinals and breaks
    precomputed bot tables) (https://github.com/TON14/L2Solo/issues/215).
- **Player-bot companions** (invite a hot living-world bot into a player party with
  follow/assist/loot/EXP participation) remain a separate living-world feature; bot
  invites keep the C4 `JoinParty(0)` + whisper refusal. **Bot-target escrow trade**
  is also a separate follow-up (native hot bots have no session/escrow model);
  player-to-player trade is fully implemented and covered. Tracked in
  https://github.com/TON14/L2Solo/issues/291.
- **Party follow-ups**: `PartySpelled` buff-icon broadcasts to party members, C4
  party loot distribution modes (drops and Adena remain killer-visible ground
  items) and the `partyKillCredit` quest quarantine flag (no native quest sets it
  today) are not wired yet. Party kills consume the overhit context once at the
  killer, apply `kill_base_rewards` before shares, send `SystemMessage 361` once
  to the killer and wash karma per member from accepted EXP through the shared
  death/quest/overhit helpers (`take_overhit_input` / `kill_base_rewards` /
  `scale_kill_reward` / `apply_karma_wash_after_exp_gain` /
  `apply_level_up_sequence` / `send_exp_change_actor_refresh`); solo kills
  delegate to `progression::grant_kill_experience`. Covered by the
  `party_rewards.rs` unit tests. The three remaining party gaps are tracked in
  https://github.com/TON14/L2Solo/issues/298.
- **CrystallizeItem** has no native domain yet and is guarded.
- **Quest catalog**: native covers Q258, dialogs and profession plans; the full C4
  quest set is not yet native-tested.
- **Death no-penalty runtime contexts:** the pure death-penalty helper covers
  arena/event/duel/PvP-zone/siege-participant/clan-war/festival exemptions and
  quartering; the hot runtime currently wires Lucky 194 and the playable-killer bit
  only. The world-rules track provides the town/peace-zone index
  (`l2-world-data::zones`, used for PvP/peace refusal), but there is no PvP-zone
  runtime flag and a peace zone is not a PvP zone; `pvp_zone` plus
  arena/event/duel/siege/clan-war/festival and quartering remain pure-helper/test
  coverage. Tracked in https://github.com/TON14/L2Solo/issues/295 (zone/flag
  follow-ups in https://github.com/TON14/L2Solo/issues/284).
- **Death/resurrection follow-ups (https://github.com/TON14/L2Solo/issues/274):** RestartPoint destinations 1/2/3
  (clan hall, castle, siege flag) and `Die` restart flags remain false/rejected because
  the native hot world does not model player clan-hall/castle/siege restart
  destinations; `corpse_ally` mass resurrection (skill 1254) and pet resurrection
  (2179) are not wired yet and are explicitly rejected with `ActionFailed` (0x25)
  before active-skill requirements or cast logic instead of being treated as
  single-target casts. Single-target 1016 is WIT-scaled and tested through the real
  request path (Elven/Shillien Oracle plus a WIT buff); 2014/2049/2062 are raw-power
  single-target casts (0/100/100) tested through the same request path, including
  exactly-one scroll-item consumption (Items 737/3936/3959) and a missing-scroll
  rejection control; non-player corpse_player targets (dead NPC/summon, disconnected
  actors) are rejected before cast start and landing re-validates the player session
  before consuming the scroll. Scroll `UseItem` -> cast dispatch (the client item-use path) is
  still not wired and remains the generic item-skill gap tracked in
  https://github.com/TON14/L2Solo/issues/295. The M2-3 resurrection batch adds
  `l2-cold-world-core::resurrect` (WIT scope/base table, death restoration,
  Mass Resurrection 1254 target selection, pet 2179 revive, entitlement lifecycle),
  C4Spec/Resurrect proofs, oracle vectors and runtime/persistence tests for scrolls,
  restoration rounding/caps, duplicate/relogin/restore-once and non-penalty clears;
  mass 1254 and pet 2179 remain unwired and explicitly rejected. The DB
  restore/resolve path is covered. PvP kill tallies (pvp/pk/karma on player
  kills) belong to the world-rules track (https://github.com/TON14/L2Solo/issues/284); the death/EXP paths already consume
  `karma`/`pk` persisted by that track.
- **Documented native deviations (https://github.com/TON14/L2Solo/issues/295):**
  (1) PK death drop refreshes the killer with `UserInfo` + `CharInfo` + `ItemsList`
  while the JS server sends `ItemsList` only; (2) quest level-up emits `ConsoleText
  95` before the `LevelUp` sequence (`SocialAction 15`, `ConsoleText 96`, `SkillsList`)
  while JS emits the LevelUp packets first; (3) resurrection sends `UserInfo`,
  `StatusUpdate`, `Revive` and `SocialAction 9` immediately on landing while JS
  delays the stand-up `SocialAction 9` by about 2.5s; (4) resurrection snapshots the
  caster's effective WIT when the cast starts (`begin_skill_cast`) rather than at
  landing as in JS, so a WIT buff applied or expiring mid-cast does not change the
  restored percent. These are deliberate, test-pinned differences tracked with the
  remaining runtime context wiring.
- **Heavy-only areas**: clan wars, castle sieges, Seven Signs lifecycle, bot
  economy/market and living-world profession progression rely on accelerated worlds
  and the deep soak rather than PR CI.
- **Party parity fields**: `exp.party.bonus` (9 values), `exp.party.cutoff`
  (10 cases) and `exp.party.shares` (5 cases) are all consumed by
  `c4_parity_vectors.rs` via `l2-party-core`; `exp.soloKill` and
  `exp.progressionCap` remain consumed as before.
- **Regeneration and posture limitations**: player regeneration follows the C4 revitalize table with effective CON/MEN, regHp/regMp/regCp and the seated/moving/idle state multipliers; clan-hall and castle recovery rate multipliers are not modeled (descoped follow-up). Native sit/stand emits a recomputed UserInfo superset after `ChangeWaitType` (the JS stance broadcast only sends `ChangeWaitType`); clients accept the extra UserInfo and `live_simple_wired_requests_over_tcp` covers the packet order.
- **Conditional-stat scope**: active-effect conditional blocks persist as `conditionalStats` in the effects JSON and are evaluated against HP/posture/gear; skill 292 is covered end to end (threshold, up/down crossing, expiry, relogin) and weapon-SA/armor/equipment HP blocks stay covered in `stat_sources.rs`. Fresh active-effect conditional rules reuse the same path without server changes.
- **Weight Penalty limitations**: thresholds, EtcStatusUpdate, regen/run-speed stats, Lv3 cast/attack guard with in-flight cast interrupt, Lv4 immobility, mid-leg speed refresh and pickup/trash/equip load changes are covered; bot-side weight handling (JS omits Lv4 immobile for bots) and trade/warehouse edge paths are not separately tested. Reference complete server review: the weight grade is consumed only for movement/regeneration multipliers and status reporting; no server-side grade-gated combat, quest or action check exists beyond the Lv4 zero-speed movement penalty (client/emulator quest gates are a documented public divergence); canonical model and frozen-parity refinement split are unchanged (#331/#340).
- **Siege relation refresh**: UserInfo self relation and viewer-dependent RelationChanged ally/enemy/auto-attackable bits are computed when packets are built (login, Appeared/stat rebuild, target selection, clan/crest updates). A periodic siege relation sync on battlefield boundary crossing or siege start/end is not implemented yet.

## D6/D7 reference-model coverage and known gaps

The D6/D7 coverage pass adds a reference model (registry + coverage matrix + oracle vectors + C4Spec component proofs) for social/events and quests/NPC/content; it is model-only and does not claim native runtime coverage for the gaps below.

- **Clans/alliances**: member limits, invite/join/cooldown/acceptance/exit/dissolve (non-leader oust returns `not_authorized`), privileges, title/crest and level-cost rules are vector-pinned (`clan-lifecycle.json`, `clan-level.json`); hot join lifecycle/cooldown/capacity and bot invite acceptance remain open (#325), clan level-up/cold auto-level remain open (#326), general alliance management runtime is open (#349); DEC-16 canonical alliance rules (cap 12 clans incl leader, creation level 5, 10-day create-after-dissolution, 24h oust/dismiss) are final reference with runtime handoff #349/#364.
- **Clan wars and sieges**: declaration/directed relation/0x10000+0x08000 bits/outgoing quartering (linked to #295/#333/#334) are modeled (`clan-war.json`); attacker-only another-castle registration refusal and defender approval are pinned; player wars, defender approval, capture/ownership transfer, battle state, HQ/siege skills, structures/guards, castle services and restart destinations remain open (#334, #295, #212, #297).
- **Seven Signs**: cycle/standings/join/contribution/claim/access/festival/certificates/Mammon/record/Strife/priest rules are modeled/vectors (`seven-signs.json`); rejected record/certificate requests leave state unchanged, registration adds the bracket fee to the pot, and smith rows follow `[to, from]` (unseal 6674->6373, upgrade 156->86); native state/status/join/access/exchange gaps remain Goal v15 one-pass clean-core runtime handoffs (#333), including UTC-vs-local timezone divergence (R-D6-5); Goal v10 A7 freezes Seven Signs as C4-canonical/runtime.
- **Olympiad/heroes/Noblesse**: Goal v12 brings all three rules into C4 scope (`C4-internal-canonical` / `C4-canonical-internal` / `runtime-handoff` #350) with target vectors in `olympiad-noblesse.json`; final targets cover subclass-75 Path-to-Noblesse (third-class not required; skills 325/326/327/1323–1327; items 7694 tiara / 6842 circlet; Hero weapons 6611–6621 PK-drop exempt), monthly Olympiad 18 initial + 3/week at days 7/14/21/28, 20:00–24:00, 22 arenas, 45 s/180 s, eligible Noblesse + third-class + main class + points > 0, min(floor(p1/3), floor(p2/3)) transfer, non-classed bonus 50, exchange > 50 @ 1000 GP/point, and the 1-hero-per-class predicate (match_count ≥ 5, wins ≥ 1, points then matches, exact tie → no hero, one-month status). Runtime remains handoff #350; recorded divergences/limits stay documented.
- **Manor/fishing/rift**: seed catalog/sow/harvest/trade, rod/shot, extractable CSV (roll = floor(rng*100), inclusive group ranges, no fallback) and diamond exchange are modeled/audited (`manor-fishing-rift.json`); manor/fishing/extractable/diamond runtime and the dead diamond-exchange link remain open (#348), while the canonical per-level sow formula and stale pre-cutover JS are annotated in the gap report.
- **Quests**: registry counts (180 defined / 16 disabled / 164 active / 41 native), declarative drop (mass-based outcomes with no-drop, sequential amounts, any-of `required_any`), deliver/gather/exchange/cashout/reward-choice/definition rules, authored reward rows, forest/recipe/third-profession invariants (finish-ready requires exact `cond == final_stage` and `kills == final_stage.count`; CAS-failed abort sends no QuestList) and runtime-state rules are vector-pinned (`quest-runtime-state.json`, `quest-declarative.json`, `quest-content.json`); 123 active quests remain unregistered (#327, #292), hook/quest-spawn/client-condition and forged show_quest gaps are recorded, and Q003/Q215/Q216/Q402 reference divergences are recorded (#335, #218); the v2.1 Q402 model/vector correction pins 3,200 EXP + coin-scaled SP 1,500..7,260 (item 1161), with the l2-quest-core Q402 reward left as a clean-core follow-up.
- **NPC/content**: template precedence, raid-entity 0.75 audit (179 raidBoss + 407 template-resolved minionId-keyed ids of 408; orphan 1437 excluded; 586 affected), Strong Type 588/7 data, 9,781 skill bindings/467 duplicates, AI 5,863 map, quest-NPC closure, spawn catalogue (3,337/10,320/22,348) and content audits are data-verified (`npc-content-audit.json`, `content-audit.json`); Grand Boss overlay is fixed (#328); RaidBossBalance policy (#335), service NPCs 8126/90001/90002 + skill catalogue/AI (#351), disabled-reason drift (#327), spawn counts/ordinals (#215) and 62/123 recipe-source item refs (#318) remain open.
- **Commands**: `node verification/c4/gen-oracle-vectors.mjs --check`, `python3 verification/c4/check-citations.py --check`, `python3 verification/c4/check-coverage.py --check` (matrix, requirements-catalog closure and hardening conventions; prints the `Coverage catalog: ...` metric), `bash verification/check-proofs.sh c4-spec` (5,008 theorem audits at Goal v11, 4,977 at the Goal v9 final state; 1,560 at the theorem-audit governance pass; 1,554 at the D3 pass; 362 D6/D7, 238 D1+D8, 109 C4Spec/WorldRules, 122 C4Spec/PvpParty, 26 C4Spec/Requirements and 18 C4Spec/Enchant scaling) and the read-only D2 data baseline check.

## D4/D5 coverage pass (C4 model, issue-linked)

This pass completes the D4 world/actor and D5 PvP/karma/arena/party/command-channel reference model without changing runtime code; it is stacked onto the D1+D8 coverage head `0267a8382`. The D4/D5 pass raised the combined registry/matrix to 256 rules and 317 rows; `C4Spec/WorldRules.lean` (109 theorems) and `C4Spec/PvpParty.lean` (122 theorems) add 231 D4/D5 theorems to the 1,279 D1+D8 stack audits, bringing the D4/D5 audited C4Spec total to 1,510, and the 14 D4/D5 oracle vector files add 856 vectors (at the D4/D5 head: 91 files / 5,289 vectors; 417 citations). With the D3 coverage pass stacked on top, the combined tree holds 316 rules / 377 rows / 102 vector files / 7,184 vectors / 434 citations and 1,554 C4Spec theorem audits at the D3 pass (1,560 after the theorem-audit governance pass). See `verification/c4/README.md`, `verification/c4/gap-report.md` section 8 and `verification/COVERAGE.md` section 8.

- **D4 world/actor (43 in-scope rules + 7 area rows + 3 out-of-scope rows / 53 rows)**: geodata codec/step/index/LOS/heuristic/barriers, movement destination/heading/StopMove, town/peace/siege/water/arena zones, aggro detection/grace/guard/social/hate/target validity/festival swarm, spawn territory/respawn/Grand Boss/day-night/corpse/managed spawns, restart locations/arena death/escape-recall, NPC AI boundaries and prototype boundary; `geodata.virtual_obstacles` and `prototype.bot_planner_wish_boundary` are recorded as out-of-scope implementation boundaries.
- **D5 PvP/party (20 rules / 26 rows)**: flag state/trigger/kill credit/relation/PvP-zone suppression/config defaults, karma PK state/guard/access/bot travel, Giran Arena zone/duel state/isolation/buff eligibility (extension), party membership/non-hostility/reward scope/distribution/loot, command channel.
- **Open runtime gaps (new issues)**: #352 hot NPC hate/retarget/skills/wander, #353 night spawns/day-night switch, #354 Grand Boss hour roll/persisted RaidBossState, #355 minion/ambient/special managed spawns, #356 water zones/drowning, #357 MoveToLocation + geodata barriers, #358 party state parity (0xEE/0x2d/distribution). Existing issues #295/#296/#297/#298/#323/#324/#332/#333/#334/#197/#215/#284/#289/#331 are primary links from the registry rows; #191 is a structured `relatedIssues` link on `npc.ai.combat_skill_choice` and prose reference, not a primary issue link.
- **Validation**: `gen-oracle-vectors.mjs --check`, `check-citations.py --check`, `check-coverage.py --check` (catalog 298/298: 284 exact + 12 alias + 2 out-of-scope; extras 20; D8 8/8; OOS 12/12; rules 316/316; hardening conventions validated), `check-proofs.sh c4-spec`, `check_item_inventory_integrity.mjs --check`, `git diff --check` and the forbidden-token leak scan. Heavy/live scenarios (multi-client PvP/party/siege, water/drowning, arena, hot bot/summon aggro) remain heavy/QA-only and are not part of PR CI.

## D3 reference-model coverage pass (model/verification only)

- **D3 coverage pass**: `verification/c4` now registers all D3a/D3b rules proposed by the discovery reports (71 D3 rules: 49 tested-only, 2 proven, 2 modeled-invariant, 18 open-gap; plus 11 roll-up area rows = 82 D3 rows). The pass adds 60 rules, 11 new oracle-vector files (1,867 vectors) and 19 `shot.cost_modifiers` vectors (1,886 new vectors; 2,203 D3 vectors), 16 new public citation ids plus 1 extended shared citation and 44 C4Spec theorems (`C4Spec/Requirements.lean` 26; D3 `C4Spec/Enchant.lean` stat scaling 18), bringing the combined tree to 316 rules / 377 rows / 102 vector files / 7,184 vectors / 434 citations / 1,554 C4Spec theorem audits at the D3 pass (1,560 after the theorem-audit governance pass). The pass adds no runtime behavior: parked/unmerged branches (`feat/c4-heal-itemskills`, `feat/c4-shield`, `feat/c4-effects`, unmerged skill/crit work) are recorded as open/partial gaps (issues 330/331/329/293/343/344/345/346/361), not as covered runtime features. Cleanse/cancel/negate/bane vectors pin pre-cutover JS/native semantics (cleanse has no dispellable filter; JS cancel/negate split), weight effect tables and the native pDef/mDef guards are corrected, and G-06 overhit context tracking is issue 361. The runtime matrix above is unchanged; new oracle vectors are the verification/c4 reference closure, not a claim that the parked runtime paths are implemented.

- **Coverage hardening pass**: stacked on develop `529780d66` (model/evidence/status only; no runtime changes): all 2,536 jsRef symbol claims resolve (0 absent; 27 rules with 45 `nativeRef` entries: 42 current-Rust mappings + 3 conceptual `rust: null`), `provenScope` qualified the governance-pass 14 proven rules/rows (5 full, 8 component, 1 bounds; final M5 expands to 33 proven/refined rules: 30 full, 3 component; proof-scope table in `verification/c4/README.md`), primary/related issue traceability adds #361/#322/#291/#362 and decision issues #363/#364 (17 decision entries), `dataEvidence` fills 5 rules, and 9 targeted vectors extend `alliance.identity_and_relations` (1->5) and `quest.abort_cleanup` (3->8) for 102 files / 7,184 vectors; `relatedRules` cross-links the PvP tally/credit, weight-penalty and reflection rule pairs. Validation: vector/catalog/citation/coverage/data-audit `--check`, `git diff --check` and leak scan pass. The reviewed delta adds the `l2solo-js-pledge-helpers` citation and ClanService/PledgeHelpers/response-index/ClanWarRules jsRef/provenance for alliance display/refusal (434 citations), the audited progression theorem claims `clampLevel_idempotent`, `clampLevel_monotone_level` and `applyAward_current_le_max`, and a nonzero-counter fallback abort vector.
- **Coverage requirements catalog and convention enforcement**: stacked on the hardening head `fda293a10`, `verification/c4/coverage-requirements.json` closes discovery coverage at 298/298 proposed IDs (284 exact + 12 alias + 2 out-of-scope; 2 D3b merge headings -> 3 D3a targets; 12 out-of-scope boundaries; 20 extras; 8/8 D8 requirements; 316/316 rules accounted), and `check-coverage.py` enforces catalog closure plus `provenScope`, `nativeRef` (42 rust + 3 conceptual), `relatedIssues`, `relatedRules`, `plan`, `dataEvidence` and decision-register conventions while printing the catalog metric on every passing run; see `verification/c4/coverage-requirements.md`.

## 7. Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization (2026-12-18; current truth; complete/maximal; ready for Goal v15 one-pass clean-core runtime)

Goal v14 completes and maximizes the Lean reference model and the Aeneas bridge without changing Rust runtime, data, live/save or tests; the runtime goal is Goal v15 one-pass clean-core runtime. The Goal v13 reference-perfect baseline is retained: `status: reference-perfect`, 316/316 rules + A1–A11 final, all nine readiness zero fields 0, `referenceProofDebt` 0, `readyForRuntime: true`, `readyForGoalV14: true` (Lean-completeness readiness) and `readyForGoalV15: true` (one-pass clean-core runtime readiness); lead-decided sign-off 3/3 (`policy-boundary`, `A7`, `A10`; no user sign-off). Authority labels: `C4-public` 257 / `C4-internal-canonical` 43 / `L2Solo-policy` 16; target classes: `C4-canonical-public` 257 / `C4-canonical-internal` 43 / `L2Solo-policy` 15 / `configurable` 1; statuses resolved 51 / runtime-handoff 265 / data-handoff 0; confidence high 79 / medium-high 237 / medium 0. Decisions and `leanCompleteness` live in `verification/c4/runtime-target-decisions.json`; `runtime-target-matrix.json`/`.md` are generated by `check-runtime-target-matrix.mjs` (`--check`/`--selftest`, 197 cases; includes `lean-completeness-matrix` and `lean-to-rust-handoff` validation); `check-reference-status.mjs --check`/`--selftest` (102 cases) keeps current-truth, blocking/crosswalk/DEC wording, the completeness matrix and the handoff pack consistent.

**Lean completeness and bridge maximization.** `verification/c4/lean-completeness-matrix.json` classifies 316/316 rules: lean-model-complete 43 / bridgeable-now 5 (all 5 bridged in Goal v14) / runtime-dependent-bridge 252 / policy 16; `pureLeanGapsRemaining` 0; `fakeBridges` 0. Bridges move 22→27 (20→25 proven, 2 runtime-equivalence; 9 refined); all 5 `bridgeable-now` rules are bridged in Goal v14 — `geodata.los`, `prototype.geodata_model`, `summon.servitor_lifecycle`, `stats.vitals_and_load` and `effect.damage_reflection` (component scope where stated; full runtime pieces remain in RTO groups). New C4Refinement modules `Reflection.lean` (`reflectionSplit_eq_effect`, `melee_reflection_split_refines_reflection`) and `Vitals.lean` (`clamp_vital_index_refines`, `clamp_vital_index_lt`, helpers) plus extended `Geodata.lean` LOS theorems (`seeOverClear_eq_losSeeOver`, `see_over_clear_refines_losSeeOver`, `see_over_clear_refines_losDecision_near2d`) carry the bridge: 105 audits across 15 modules (up from 96 audits / 13 modules); 105/105 `#print axioms`, standard axioms only, no `sorry`/`admit`, 0 warnings. The 3 P3 pure-Lean closures are preserved (`damage.reflection`, `enchant.stat_scaling`, `req.bitmask_evaluator`).

**Pure-Lean model completions.** C4Spec starts from the 5,117-theorem baseline and adds 84 persist-all Effects theorems (buffs, debuffs, toggles, periodic DoT/HoT/mana state, remaining expiry, phase and restore order: `PersistAllEffect`, `PeriodicState`, `persistAllEffects`, `pruneAllEffects`, `serializeAllOne`, `deserializeAllOne` and their invariants), 67 Pvp/Shots/Economy general invariants (`pvp.kill_tally` complete kill-outcome partition, `shot.item_grade_compatibility` general iff/known tables, `shop.castle_tax` exact floor-quotient and general quoteChanged), 169 declared model-lean-2 second-wave general invariants (160 rule-mapped — Combat 30, WeaponSets 60, Pet 35, Social 30, Economy 5 — plus 9 helper lemmas); final exact totals: 5,437 C4Spec audits and 5,152 rule theorem claims. C4Spec has 61 modules / 61 proof modules, standard axioms only, no `sorry`/`admit`, 0 warnings and 0 unlisted/unaudited declarations after final sync.

**Runtime handoff (Goal v15 one-pass clean-core runtime).** 10 groups / 273 rule ids (+1 non-RTO residual enchant.stat_scaling#1): `RTO-01..RTO-10` cover 265 runtime-handoff rules + 8 resolved rules with residual runtime-equivalence components; `enchant.stat_scaling#1` stays outside RTO as a handoff note. `verification/c4/lean-to-rust-handoff.json` + `.md` carries the per-RTO/rule handoff: Lean spec/defs, canonical constants/defaults, expected vectors, edge/invariant list, acceptance criteria, implementation notes, pass order/dependencies and the blocking re-promotion plan. Runtime pass order: data/loader → combat/A6 → SA/pet → death/party/Q402/expMul/overhit → weight/shop/clan/etc → Noblesse/Olympiad/Hero → conformance/blocking re-promotion + Aeneas closure. Blocking re-promotion (after runtime alignment, adapter/conformance parity and lead approval): `magic.resist_outcome`, `hit.blow_land`, `magic.success_rate`, `resurrect.mass`, `resurrect.pet` and the other advisory RTO-05/RTO-10 rules.

**Final targets.** A6 combat: shield block-first with 2 × DEX conditional perfect (perfect damage 1, no crit); magic crit ×4 before two-stage resist in every branch (helper offsets −130/−100, clamps [0,95]/[1,95], WIT² ratio, caster-state adjust 0/+160); magic crit `casterWIT × 0.5 × mCritRateMul + mCritRateAdd` with no armed gate; blow landing `min(80, positional × height × DEX × blowRate × (blowChanceParam+100)/100 × casterBlowMult)`; blow damage 6.0 crit-add, continuous spread, positional crit tables, no minimum-1 guard; double-precision with truncation at application; effect landing public/data target with explicit 80/50/40 defaults. SA: 120 s / 20 / 1 / WIT / 5% bindings, no −50% speed, item proc then effect landing, 15 s L2Solo compatibility policy. Pet 2179 WIT factor `1 + WIT bonus/100` (WIT 20 → 1.00, WIT 1 → 0.40, WIT 99 → 47.20; power 200 full at WIT ≥ 6, 80/84/88/92/96% at WIT 1–5); ineligible-pet eligibility defaults; mass 1254 range 200. Shop tax parser keyword/fields and final formulas. Noblesse/Olympiad/Hero final targets (subclass 75 + Path; skills 1323–1327 + 325/326/327; Harmony 250 / Symphony 400; Hero weapons 6611–6621; Olympiad 18+3/week, 20:00–24:00, 22 arenas, 45/180 s, exchange >40 cap 2000 @1000 GP/point, hero/standby +100, classless 50, transfer `min(floor(p1/3), floor(p2/3))`, match_count ≥ 5 / wins ≥ 1 / exact tie → no hero, season reset, post-C4 hero-skill script excluded, Hero weapon passives as PvP anchor). Giran Arena 6 rules are a final L2Solo-policy non-C4 extension (`runtime-handoff` #332). Policy/configurable defaults final: persist-all effect expiry (L2Solo-policy, high; C4Spec/Effects now formalizes and proves persist-all state, remaining expiry, phase and restore order — 84 Goal v14 theorems), raid balance configurable default off with optional 0.75 flag, 15 s PvP flag.

**Regression protection.** The existing C4 Rust tests are 40/40 unchanged and the existing `c4_parity_vectors` / `c4_reference_vectors` binaries are unchanged; Rust tests read only non-A6 vectors. Updated target vectors fail the frozen conformance adapter; there are no new semantic findings. Blocking: 75 rules (`hit.blow_land`, `resurrect.mass` and `resurrect.pet` demoted with crosswalk; `magic.success_rate` demoted per blocking note (vacuous legacy-adapter pass; divergence magic.success_rate#1); `magic.resist_outcome` advisory; data reconciliation vectors split to `d2-reconciliation.json` under non-blocking `shop.price_resolution`; re-promotion of `magic.resist_outcome`, `hit.blow_land`, `magic.success_rate`, `resurrect.mass`, `resurrect.pet` and the other advisory RTO-05/RTO-10 rules follows the documented policy after Goal v15 runtime alignment and lead approval); crosswalk 22 entries / 20 explained / 15 explained runtime-lag / 2 unsupported / 0 unapplied; mismatch 18 rules / 129 vectors / 0 new-finding; conformance pass 113 / fail 18 / unsupported 79 / not-executed 106; adapter 4,306 handled / 3,392 supported = 3,263 pass / 129 fail / 914 unsupported; union 3,887/7,428 (52.33%). Vectors 7,428 across 103 files (+43 vs 7,385): `olympiad-noblesse.json` 50, `shop-tax.json` 56, `effects.json` 87 (the `restore-filter-expired` vector is now aligned to the persisted schema: `debuff1` kept, `buff2` expired, `dot1` displaced, after the generator fix), `item-data-invariants.json` 16 (8 item / 8 craft) + `d2-reconciliation.json` 14 under non-blocking `shop.price_resolution`, A6 target vectors updated (`hit-land.json` 198, `damage-formulas.json` 107, `hit-crit.json` 84, `resurrect-mass-pet.json` 56). Citations 549.

**C4 reference data closure (D2-11).** Full C4 snapshot 7,849 items = 7,838 public + 11 four-build-only; local 6,087; missing 1,762 (179 recipe + 64 quest); 782 recipes; 179 recipe ids and 64 quest ids all present in the snapshot; 123 quest refs / 113 contract refs / 56 missing local; public recipe refs 7,779/634 vs canonical 6,865/533; stackable 5,455/2,394; numeric audit 11 price / 18 weight / NPC fee 325+457 / list 71 = 72 / NPC 7420; closure 0 against the snapshot. Tracked artifacts: `verification/c4/data-audit/c4-full-item-snapshot.json`, `c4-full-recipe-snapshot.json`, `check_d2_reconciliation.mjs`, `d2-reconciliation-baseline.json`; local data import/loader/DB is a Goal v15 one-pass clean-core runtime obligation.

**Formal and divergence state.** `referenceProofDebt` 0; 5,437 C4Spec audits (baseline 5,117 + 84 persist-all Effects + 67 Pvp/Shots/Economy + 169 declared model-lean-2: 160 rule-mapped + 9 helper lemmas); 105 audits across 15 modules; 27 bridged (25 proven + 2 runtime-equivalence), 9 refined; 5,152 rule theorem claims; three P3 pure-Lean closures (`enchant.stat_scaling`, `req.bitmask_evaluator`, `damage.reflection`). Divergence ledger v2: 417 divergences / 224 rules / 29 decisions (6 Noblesse/Olympiad folded; documented-final 193 / runtime-equivalence-obligation 186 / policy-final 24 / data-closed-by-c4-snapshot 14; `openUnresolvedDivergences` 0; all 29 decisions final with Goal v15 one-pass clean-core runtime wording).

**Commands (Goal v14).** `node verification/c4/gen-oracle-vectors.mjs --check`, `node verification/c4/gen-crosscutting-catalog.mjs --check`, `python3 verification/c4/check-citations.py --check`, `python3 verification/c4/check-coverage.py --check`, `bash verification/check-proofs.sh c4-spec`, `bash verification/check-proofs.sh c4-refinement`, `python3 verification/c4/check-theorem-audits.py --check`, `node verification/c4/check-reference-status.mjs --check` / `--selftest`, `node verification/c4/check-runtime-target-matrix.mjs --check` / `--selftest`, `node verification/c4/data-audit/check_item_inventory_integrity.mjs --check`, `node verification/c4/data-audit/check_d2_reconciliation.mjs --check`, `node verification/c4/conformance/run-conformance.mjs --blocking`, `git diff --check`.

### 7.1 Historical Goal v13 C4 Reference Perfection (2026-12-18; retained historical evidence; superseded by §7 Goal v14 current truth above)

Goal v13 closes reference perfection for all 316 rules and A1–A11 (`status: reference-perfect`, `readyForRuntime: true`, `readyForGoalV14: true`, lead-decided; 3/3 sign-off items `policy-boundary`/`A7`/`A10` lead-decided on 2026-12-18, no user sign-off; all nine readiness zero fields 0). It makes no Rust runtime, data or live/save change; the runtime goal is Goal v14 clean-core runtime, and the 10 `runtimeEquivalenceObligations` groups cover that runtime work separately from the final reference target (273 rule ids = all 265 runtime-handoff rules + 8 resolved rules with residual runtime-equivalence components). Decisions are in `verification/c4/runtime-target-decisions.json`; `runtime-target-matrix.json` / `.md` are generated by `check-runtime-target-matrix.mjs` (`--check` / `--selftest` in CI `c4-verification.yml` `c4-spec`); `check-reference-status.mjs --check`/`--selftest` keeps blocking/crosswalk/DEC wording consistent.

**Final ledger.** Authority labels: `C4-public` 257 / `C4-internal-canonical` 43 / `L2Solo-policy` 16; target classes: `C4-canonical-public` 257 / `C4-canonical-internal` 43 / `L2Solo-policy` 15 / `configurable` 1; statuses resolved 51 / runtime-handoff 265 / data-handoff 0; confidence high 79 / medium-high 237 / medium 0. A1–A11 are final: A1, A7, A10, A11 resolved; A2–A6, A8, A9 runtime-handoff.

**Final targets.** A6 combat: shield block-first with 2 × DEX conditional perfect (perfect damage 1, no crit); magic crit ×4 before two-stage resist in every branch (helper offsets −130/−100, clamps [0,95]/[1,95], WIT² ratio, caster-state adjust 0/+160); magic crit `casterWIT × 0.5 × mCritRateMul + mCritRateAdd` with no armed gate; blow landing `min(80, positional × height × DEX × blowRate × (blowChanceParam+100)/100 × casterBlowMult)`; blow damage 6.0 crit-add, continuous spread, positional crit tables, no minimum-1 guard; double-precision with truncation at application; effect landing public/data target with explicit 80/50/40 defaults. SA: 120 s / 20 / 1 / WIT / 5% bindings, no −50% speed, item proc then effect landing, 15 s L2Solo compatibility policy. Pet 2179 WIT factor `1 + WIT bonus/100` (WIT 20 → 1.00, WIT 1 → 0.40, WIT 99 → 47.20; power 200 full at WIT ≥ 6, 80/84/88/92/96% at WIT 1–5); ineligible-pet eligibility defaults; mass 1254 range 200. Shop tax parser keyword/fields and final formulas. Noblesse/Olympiad/Hero final targets (subclass 75 + Path; skills 1323–1327 + 325/326/327; Harmony 250 / Symphony 400; Hero weapons 6611–6621; Olympiad 18+3/week, 20:00–24:00, 22 arenas, 45/180 s, exchange >40 cap 2000 @1000 GP/point, hero/standby +100, classless 50, transfer `min(floor(p1/3), floor(p2/3))`, match_count ≥ 5 / wins ≥ 1 / exact tie → no hero, season reset, post-C4 hero-skill script excluded, Hero weapon passives as PvP anchor). Giran Arena 6 rules are a final L2Solo-policy non-C4 extension (`runtime-handoff` #332). Policy/configurable defaults final: persist-all effect expiry (confidence high; C4Spec/Effects proves the buffs-only persistence kernel; persist-all runtime implementation and regression-matrix wording alignment are Goal v14 clean-core runtime handoff #293 — no claim that persist-all is formally proven), raid balance configurable default off with optional 0.75 flag, 15 s PvP flag.

**Regression protection.** The existing C4 Rust tests are 40/40 unchanged and the existing `c4_parity_vectors` / `c4_reference_vectors` binaries are unchanged; Rust tests read only non-A6 vectors. Updated four-build target vectors fail the frozen conformance adapter; there are no new semantic findings. Blocking: 75 rules (`hit.blow_land`, `resurrect.mass` and `resurrect.pet` demoted with crosswalk; `magic.success_rate` demoted per blocking note (vacuous legacy-adapter pass; divergence magic.success_rate#1) entries; `magic.resist_outcome` advisory; data reconciliation vectors split to `d2-reconciliation.json` under non-blocking `shop.price_resolution`); crosswalk 22 entries / 20 explained / 15 explained runtime-lag / 2 unsupported / 0 unapplied; mismatch 18 rules / 129 vectors / 0 new-finding; conformance pass 113 / fail 18 / unsupported 79 / not-executed 106; adapter 4,306 handled / 3,392 supported = 3,263 pass / 129 fail / 914 unsupported; union 3,887/7,428 (52.33%). Vectors 7,428 across 103 files (+43 vs 7,385): `olympiad-noblesse.json` 50, `shop-tax.json` 56, `effects.json` 87, `item-data-invariants.json` 16 (8 item / 8 craft) + `d2-reconciliation.json` 14 under non-blocking `shop.price_resolution`, A6 target vectors updated (`hit-land.json` 198, `damage-formulas.json` 107, `hit-crit.json` 84, `resurrect-mass-pet.json` 56). Citations 549.

**C4 reference data closure (D2-11).** Full C4 snapshot 7,849 items = 7,838 public + 11 four-build-only; local 6,087; missing 1,762 (179 recipe + 64 quest); 782 recipes; 179 recipe ids and 64 quest ids all present in the snapshot; 123 quest refs / 113 contract refs / 56 missing local; public recipe refs 7,779/634 vs canonical 6,865/533; stackable 5,455/2,394; numeric audit 11 price / 18 weight / NPC fee 325+457 / list 71 = 72 / NPC 7420; closure 0 against the snapshot. Tracked artifacts: `verification/c4/data-audit/c4-full-item-snapshot.json`, `c4-full-recipe-snapshot.json`, `check_d2_reconciliation.mjs`, `d2-reconciliation-baseline.json`; local data import/loader/DB is a Goal v14 runtime-equivalence obligation.

**Formal and divergence state.** Reference proof obligations 0; C4Spec 5,117 (prior 5,045; +72 A6/pet/resurrect/social), C4Refinement 96 / 13 modules (new Combat, EnchantScaling and Requirements modules; damage.reflection, enchant.stat_scaling and requirements bitmask bridges; 22 bridged = 20 proven + 2 runtime-equivalence; 9 refined), claims 4,821; three P3 pure-Lean closures (`enchant.stat_scaling`, `req.bitmask_evaluator`, `damage.reflection`). Divergence ledger v2: 417 divergences / 224 rules / 29 decisions (6 Noblesse/Olympiad folded; documented-final 193 / runtime-equivalence-obligation 186 / policy-final 24 / data-closed-by-c4-snapshot 14; `openUnresolvedDivergences` 0; all 29 decisions final with Goal v14 runtime wording).

**Commands (Goal v13).** `node verification/c4/gen-oracle-vectors.mjs --check`, `node verification/c4/gen-d67-vectors.mjs --check`, `node verification/c4/gen-crosscutting-catalog.mjs --check`, `python3 verification/c4/check-citations.py --check`, `python3 verification/c4/check-coverage.py --check`, `bash verification/check-proofs.sh c4-spec`, `bash verification/check-proofs.sh c4-refinement`, `node verification/c4/check-reference-status.mjs --check` / `--selftest`, `node verification/c4/check-runtime-target-matrix.mjs --check` / `--selftest`, `node verification/c4/data-audit/check_item_inventory_integrity.mjs --check`, `node verification/c4/data-audit/check_d2_reconciliation.mjs --check`, `node verification/c4/conformance/run-conformance.mjs --blocking`, `git diff --check`.

### 7.2 Historical Goal v12 snapshot (2026-12-18)

> **Historical Goal v12 snapshot (2026-12-18).** Superseded by §7 Goal v14 current truth above; counts, labels and runtime-handoff wording below are historical.

Goal v12 closes reference certainty for all 316 rules and A1–A11 (`status: reference-complete`, `semanticUnresolved: 0`, `modelSyncDebt: 0`, `readyForRuntime: true`, `readyForGoalV14: true`); it is lead-decided (no user sign-off) and makes no Rust runtime, data or live/save change. The runtime handoff is Goal v14 clean-core runtime. Decisions are in `verification/c4/runtime-target-decisions.json`; `runtime-target-matrix.json` / `.md` are generated by `check-runtime-target-matrix.mjs` (`--check` / `--selftest` in CI `c4-verification.yml` `c4-spec`), and `check-reference-status.mjs --check`/`--selftest` keeps blocking/crosswalk/DEC wording consistent. The Goal v9, Goal v10 and Goal v11 sections below are historical snapshots; their runtime-handoff wording is superseded by Goal v13.

**Final ledger and sign-off.** `C4-public` 261 / `C4-internal-canonical` 39 / `L2Solo-policy` 16; target classes `C4-canonical-public` 261 / `C4-canonical-internal` 39 / `L2Solo-policy` 15 / `configurable` 1. The 36 internal labels are finalized as `C4-internal-canonical`; A7 top-level is `C4-public` / `resolved`; A10 top-level is `L2Solo-policy` / `resolved`; the three sign-off items `policy-boundary`, `A7` and `A10` are lead-decided and signed off on 2026-12-18 (no user sign-off). Rule-status tallies (resolved / runtime-handoff / data-handoff) = resolved 51 / runtime-handoff 263 / data-handoff 2.

**Regression protection for the final targets.** The 11 former default rows are final with their regression assets unchanged where the model was already synced: `craft.recipe_data` / `item.data_reference_integrity` (D2 data-audit baseline; 782 recipes; 179 missing ids confirmed present in full C4 item data, data-handoff #318/#359); `enchant.chance_and_safe` (defaults 40/66/52/54, safe max 3, full-body 4; runtime #321/#347); `prototype.geodata_model` (`resolved`); `siege.castle_services_and_recovery` (runtime #212/#334); `shop.castle_tax` (#317); `clan_hall.auction_and_rent` (`nDay` pass-through default 7, 24 h/8-fail, static table; #349); `manor.order_and_trade` (final accounting; #348); `sa.weapon_procs` (#329); `servitor.exp_penalty` (final EXP-only, 46 blocking vectors unchanged; #322/#387); `resurrect.pet` (full-restore default, WIT limitation; #295/#322). A2–A6 are closed to final defaults; the Goal v11 C4Spec/Combat and C4Spec/Manor target vectors (shield block-first conditional perfect, magic crit ×4 before resist, manor accounting, etc.) remain the reference regression set. `magic.resist_outcome` stays advisory in the 79-rule blocking set with its crosswalk explanation; re-promotion requires Goal v14 clean-core runtime/adapter 14/14 plus lead approval.

**New final targets and policy boundaries.** Noblesse/Olympiad (all three rules) are in C4 scope (`C4-internal-canonical` / `C4-canonical-internal` / `runtime-handoff` #350) with target vectors in `olympiad-noblesse.json` and C4Spec/Social proofs: Noblesse = subclass 75 + Path to a Noblesse (third-class not required), skills 325/326/327/1323–1327, items 7694/6842, Hero weapons 6611–6621 (PK-drop exempt); Olympiad = monthly 18 initial + 3/week (days 7/14/21/28), 20:00–24:00, 22 arenas, 45 s/180 s, eligible Noblesse + third-class + main class + points > 0, `min(floor(p1/3), floor(p2/3))` transfer, non-classed bonus 50, exchange > 50 @ 1000 GP/point, 1 hero/main class (match_count ≥ 5, wins ≥ 1; points then matches; exact tie → no hero; one-month status). Giran Arena's 6 rules are a final L2Solo-policy non-C4 extension (`runtime-handoff` #332). The 9 L2Solo-policy + 1 configurable decisions are final: persist-all effect expiry across logout/relogin (L2Solo-policy, `runtime-handoff` #293), configurable raid balance defaulting to raw C4 overlay with optional 0.75 flag default off, preserved pet damage-share/level-penalty/overcap/15 s PvP flag policies, and resolved beginner reward, QA preset, A* heuristic and bot town-travel policies.

**Formal proof debt and runtime-only lag (separate).** Formal proof debt is 33 formal-only items: 19 bridged (17 proven, 2 partial), 9 refined, 13 post-runtime proof-debt items and 3 optional P3 pure-Lean bridgeable follow-ups (`enchant.stat_scaling`, `req.bitmask_evaluator`, `damage.reflection`); `semanticUnresolved` 0; no fake bridge. `C4Refinement` has 68 audited theorems in 10 modules (new `C4Refinement/Servitor.lean` and `C4Refinement/HardCaps.lean`); C4Spec has 5045 audits and 4742 rule theorem claims. Runtime-only lag: 17 mismatch rules / 102 vectors / 0 new-finding; crosswalk 19 entries / 12 explained runtime-lag / 2 unsupported; blocking 79 PASS; existing tests 40/40; conformance status 117 pass / 17 fail / 76 unsupported / 106 not-executed; adapter 4,296 handled (58.17%) / 3,416 supported (46.26%) = 3,314 pass / 102 fail / 880 unsupported; union 3,911 / 7,385 = 52.96%; 102 oracle-vector files / 7385 vectors; 547 citations; 417 divergences across 224 rules and 29 decisions; 377 coverage rows (12 non-rule coverage-boundary rows) / catalog 298/298; depth 316/316 (A 83 / B 116 / C 89 / D 28 / E 0).

**Commands (Goal v12).** `node verification/c4/gen-oracle-vectors.mjs --check`, `node verification/c4/gen-d67-vectors.mjs --check`, `node verification/c4/gen-crosscutting-catalog.mjs --check`, `python3 verification/c4/check-citations.py --check` (547 citations; forbidden-token scan clean), `python3 verification/c4/check-coverage.py --check` (377 rows / 316 rules; catalog 298/298), `bash verification/check-proofs.sh c4-spec` (5045 audits), `bash verification/check-proofs.sh c4-refinement` (68 audits), `node verification/c4/check-reference-status.mjs --check`/`--selftest`, `node verification/c4/check-runtime-target-matrix.mjs --check`/`--selftest`, `node verification/c4/conformance/run-conformance.mjs --blocking` (79 rules PASS; existing tests 40/40), `git diff --check`. Goal v14 clean-core runtime implements the final target; no Rust runtime, data or live/save change is part of Goal v12.

## Lean formalization depth and P2 closure (historical Goal v11 snapshot; M5 depth baseline `ec1b426e3` + Goal v9 reference/residual closure + Goal v10 runtime-target freeze + Goal v11 model-sync freeze)

Final integrated state (Goal v11 historical snapshot; Goal v9 reference/residual-closure counts + Goal v10 runtime-target freeze + Goal v11 model-sync freeze; M5 depth baseline `ec1b426e3`; superseded by §7 Goal v14 current truth): all 316 registry rules are at their target depth; **0 not-modeled, 0 below-target**; current = targets A 83 / B 116 / C 89 / D 28 / E 0. C4Spec: 5,008 theorem audits in `C4Spec/CheckAxioms.lean` (4,977 at Goal v9 + 31 Goal v11 model-sync: Combat +4, Manor +27); 4,699 rule theorem claims; refinement bridge: 62 audited theorems in 8 modules (Economy, Enchant, Geodata, Progression, ShopPrice, Siege, Warehouse, WeightPenalty); 17 bridged rules (15 `proven`, 2 `partial`); 9 rules classified `refined`. Kernel counts: Progression 13, C4Lean 20, Economy 9, Combat 7, Stat 7, Geodata 9, Planner 9, Wish 11. No runtime/data or live-save file changed in the depth pass or reference closure; the v2.1 Q402 update changes only C4Spec/DataSchema + quest-content vectors (+3 audits, +4 vectors; runtime `l2-quest-core` Q402 reward remains a clean-core follow-up). **v2.1 death/party model update:** C4Spec/DeathPenalty, Clan, Party, Eligibility, PvpParty and Config encode the internal provisional canonical death linear taper (percent=max(4,10-(level-1)/8), halfBps=max(800,2000-25*(level-1)), truncation normal/quarter, enemy/war either-direction 25% quartering, same pledge/alliance friendly, gated enemy peaceCell zero, specialZone rational multiplier, dontDecexp skip, Lucky <5 && knows with counter caveat, 10/7/4 retired) and party model (10-entry table ending 1.72, >=20 bonus-count-only exclusion, strict 3-D 1500 reward range, pool-before-bonus truncation+remainder, post-share gap/EXP-only overhit/exprate nested truncations; quest credit 2500/400 kept separate). Frozen runtime/data remain on the legacy models; D-01..D-10 are final/resolved/no-change and D-11 resolved; canonical runtime-lag mismatches are triaged in `divergence-crosswalk.json` (#295/#291/#363/#375/#387/#361) and `death.karma_item_drop` is in the 79-rule blocking set (80 at Goal v10; `magic.resist_outcome` demoted at Goal v11 with justification). **Goal v8 reference closure (v2.2):** D-02/DEC-14, D-03/DEC-15, D-04/DEC-20, D-07/DEC-19 (#387), D-09/DEC-27 (#361) and D-11 final/resolved; canonical `weight.penalty_grade_and_effects` is proven/full in `C4Spec.Stats` with `refinementStatus: none` while frozen-parity `C4Refinement.WeightPenalty` theorems remain attached to `inventory.weight_limit_and_penalty` (weight refinement is an explicit ceiling; complete server review found no grade-gated combat/quest/action check beyond the Lv4 zero-speed penalty); findings #365–#371 reference-resolved (#369/#371 reclassified reference-corrected). **Goal v9 reference/residual closure (2026-12-18):** DEC-11 final (Q501/Q503 both floor/truncation; pre-cutover JS Q503 round frozen-runtime/JS divergence, frozen adapter round crosswalk-documented; #292); DEC-16 final-fixed (alliance cap 12 incl leader, creation level 5, 10-day/24h rules; public C4 guide + pinned Mobius/Lisvus defaults + four-build cross-check; later chronicles C1 5 / C5+ 3; independent retail certification explicit ceiling; #349/#364); party table unchanged and publicly corroborated (C3.06 2-8 + public C4-era before-tables 2-9 incl 72%/1.72; Classic/H5 differ); D-07 pet fixed-split EXP+SP expMul parity (frozen runtime EXP-only parity #322/#387; actor-Expertise-on-pets unconfirmed explicit limitation); restore-200 binary formula with caster-stat/WIT ceiling (blocking vectors unchanged; #322/#295); weight Lv4 complete-review disposition; shop tax-complement parser provenance with token-name explicit ceiling (#317); servitor binary scope explicit ceiling (EXP-only solo / EXP+SP party public-emulator policy; frozen blocking vectors EXP-only; #322); #143 resolved by c6394b7de (separate from valid reward-group overall>100, 11 groups max 200). Both partial rules and weight refinement remain explicit ceilings; death/party Aeneas refinement is intentionally deferred to Goal v14 clean-core runtime (do not bridge frozen legacy kernels). Final totals (Goal v11 current): 5,008 C4Spec audits, 4,699 claims, 62 Aeneas refinement audits across 8 modules (17 bridged: 15 proven, 2 partial; 9 refined), 102 files / 7,343 vectors, 531 citations, 411 divergences / 221 rules / 29 decisions, 14 tables / 5 audits, classification 162 tested-only / 51 modeled-invariant / 45 open-gap / 25 data-verified / 24 proven / 9 refined, conformance mismatch 17 documented rules / 102 vectors with 0 new-finding, blocking 79 PASS, existing tests 40/40, crosswalk 19 entries / 12 explained runtime-lag / 2 unsupported / 0 unapplied; `modelSyncDebt` 0 resolved, `readyForRuntime` true.

| Domain | Rules | A cur/tgt | B cur/tgt | C cur/tgt | D cur/tgt | E cur/tgt | Not modeled | Below target |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| D1 | 51 | 15/15 | 13/13 | 23/23 | 0/0 | 0/0 | 0 | 0 |
| D2 | 40 | 12/12 | 17/17 | 8/8 | 3/3 | 0/0 | 0 | 0 |
| D3a | 38 | 7/7 | 3/3 | 28/28 | 0/0 | 0/0 | 0 | 0 |
| D3b | 33 | 3/3 | 18/18 | 12/12 | 0/0 | 0/0 | 0 | 0 |
| D4 | 43 | 11/11 | 20/20 | 12/12 | 0/0 | 0/0 | 0 | 0 |
| D5 | 20 | 10/10 | 9/9 | 0/0 | 1/1 | 0/0 | 0 | 0 |
| D6 | 54 | 23/23 | 23/23 | 3/3 | 5/5 | 0/0 | 0 | 0 |
| D7 | 34 | 2/2 | 13/13 | 1/1 | 18/18 | 0/0 | 0 | 0 |
| D8 | 3 | 0/0 | 0/0 | 2/2 | 1/1 | 0/0 | 0 | 0 |
| **Total** | **316** | **83/83** | **116/116** | **89/89** | **28/28** | **0/0** | **0** | **0** |

**C4Spec/refinement modules.** Final C4Spec modules by pass: D1 progression/rewards/death/resurrection: DeathPenalty, Drops, Eligibility, ExpMul, Karma, LevelUp, Party, Pet, Progression, Pvp, Quest, QuestState, Rates, Resurrect, Rewards, SevenSigns, Sp; D2 economy/inventory/drop/warehouse/trade/shop: Craft, Drops, Economy, Enchant, Inventory, ItemSchema, Items, Store, Trade, Warehouse; D3a combat/stats/timing/modifiers: Combat, Modifiers, Npc, Stats, Timing; D3b effects/skills/shots: Effects, Enchant, Reflection, Regen, Shots, SkillReq, SkillTargets, Skills, Summons, WeaponAbilities, WeaponSets; D4 world/actor: Aggro, Geodata, Movement, PvpParty, Restart, WorldRules; D5 PvP/party/command-channel: Config, PvpParty, WorldRules; D6 social/events: Clan, Events, Manor, SevenSigns, Siege, Social; D7 quests/NPC/content: Content, DataSchema, QuestFlow, QuestRuntime; D8 rounding/RNG/data: ItemSchema, Rng, Rounding; Shared/support modules (no direct rule model claims): BridgeKernels, Requirements. Refinement modules: `C4Refinement/Economy.lean`, `C4Refinement/Enchant.lean`, `C4Refinement/Geodata.lean`, `C4Refinement/Progression.lean`, `C4Refinement/ShopPrice.lean`, `C4Refinement/Siege.lean`, `C4Refinement/Warehouse.lean`, `C4Refinement/WeightPenalty.lean` (62 audits; 8 modules; 17 bridged rules: 15 proven + 2 partial; 9 rules classified `refined`). Full decomposition: `COVERAGE.md` section 8.5; asset inventory/audit note: `verification/c4/lean-assets.md` section 8. Governance closure (`check-theorem-audits.py --check`, 10 Lean projects): C4Spec 2,060 at the governance baseline (`b68725835`) -> 4,977 in the Goal v9 state (+48 goal-v9 audits: D-07 12, restore-200 4, weight 5, DEC-11 5, DEC-16 22) -> 5,008 at Goal v11 (+31 model-sync: Combat +4, Manor +27), 0 unlisted/0 unaudited; `BridgeKernels` contributes 46 theorems. M0 introduced the A–E taxonomy/target mapping; M5 baseline audit `tmp/c4-depth-audit-baseline.md`, final audit `tmp/c4-depth-audit-final.md` (task-12).

**Goal v10 C4 runtime target freeze (historical target freeze; MSD-01..MSD-03 resolved by Goal v11; no runtime/data/model/vector change at the freeze):** `runtime-target-matrix.json`/`.md` and `runtime-target-decisions.json` (checker `check-runtime-target-matrix.mjs`, CI `c4-verification.yml` `c4-spec` `--check`/`--selftest`) label 316/316 rules (C4-public 250, C4-internal-provisional 36, L2Solo-policy 10, explicit-ceiling 11, out-of-scope 9; target classes include configurable 1; 100 sparse overrides + 216 component/default rows; statuses resolved 50 / runtime-handoff 237 / explicit-ceiling 20 / out-of-scope 9), freeze A1–A11, and record lead sign-off (`policy-boundary`, `A7`, `A10`; required 3, pending 0, signed-off 3; 2026-12-18). `formalProofDebt` = 33 formal-only items (proof-debt 22 / runtime-dependent 11 / semantic-target 0; 17 bridged = 15 proven + 2 partial; 9 refined); at the freeze `runtimeOnly` = 16 mismatch rules / 98 vectors / 0 new-finding + 18 crosswalk / 11 explained runtime-lag / 2 unsupported; `modelSyncDebt` = MSD-01 manor.order_and_trade, MSD-02 hit.shield_block + damage.physical_skill_resolution, MSD-03 magic.resist_outcome + damage.magic_formula (all resolved by Goal v11). Death/party Aeneas refinement and Enchant/Siege/weight ceilings target Goal v14 clean-core runtime; no fake bridge claims.

**Goal v11 C4 reference model-sync freeze (historical snapshot — superseded by §7.1 historical Goal v12 snapshot and §7 Goal v14 current truth; no Rust runtime/data/live change):** Goal v11 resolves MSD-01..MSD-03 (`modelSyncDebt` 0; `readyForRuntime` true) and syncs C4Spec/Combat, C4Spec/Manor, proofs and oracle vectors to the Goal v10 target; Goal v14 clean-core runtime implements the synced target. C4Spec 5,008 audits (Combat +4, Manor +27), 62 refinement audits, 4,699 rule claims (+31); 102/7,343 vectors (+42: hit.shield_block 46, magic.resist_outcome 14, damage.physical_skill_resolution 9, damage.magic_formula 16, damage.rounding_and_minimum 13, manor.order_and_trade 38, manor.sow_chance 11); 531 citations; 411/221/29 divergences; 377 coverage rows (12 non-rule coverage-boundary rows) / catalog 298/298; depth 316/316; authority labels 250/36/10/11/9; policy boundary 22 items / 5 scope rulings (6 component rows); sign-off 3/3. Conformance: status pass 117 / fail 17 / unsupported 76 / not-executed 106; adapter 4,296 handled / 3,416 supported = 3,314 pass / 102 fail / 880 unsupported; existing-oracle 549 executed (7.48%; 626 file-level); union 3,911..3,911 / 7,343 (53.26%); mismatch 17 documented-divergence rules / 102 vectors / 0 new-finding; crosswalk 19 entries / 12 explained runtime-lag / 2 unsupported / 0 unapplied; blocking 79 PASS (magic.resist_outcome demoted with justification; re-promote after Goal v13 passes 14/14 + lead approval); existing tests 40/40; formal proof debt 33 items (17 bridged = 15 proven + 2 partial; death/party Aeneas deferral to Goal v13); runtime-only lag 17 rules / 102 vectors / 0 new-finding; matrix checker selftest 30 cases (was 27); reference-status selftest 52 cases. No Rust runtime/data/live change; Goal v14 clean-core runtime handoff.

**P2 closure matrix.**

| P2 closure check | Final value | Command |
| --- | --- | --- |
| Registry / coverage matrix | 377 rows, 316 registry rules, 0 unmapped; catalog: 298/298 proposed IDs (284 exact + 12 alias + 2 out-of-scope); merge headings 2/2 (3 D3a targets); extras 20 (16 baseline-D1 + 1 baseline-D3 + 3 D8); D8 requirements 8/8; out-of-scope boundaries 12/12; registry rules 316/316 accounted | `python3 verification/c4/check-coverage.py --check` |
| jsRef symbol resolution | 2536/2536 claims resolve (0 absent) | `python3 verification/c4/check-jsref-symbols.py --check` |
| Oracle vectors | 102 files / 7,343 vectors; committed SHA-256 hashes match | `node verification/c4/gen-oracle-vectors.mjs --check` |
| Citations | 531 citations validated; forbidden-token scan clean | `python3 verification/c4/check-citations.py --check` |
| Reference divergences / table schemas | 411 divergences across 221 rules, 29 decisions (411 with public citations); 14 tables / 5 audits | `node verification/c4/gen-crosscutting-catalog.mjs --check` |
| Theorem-audit closure | C4Spec 5,008, C4Refinement 62, kernels (Progression 13, C4Lean 20, Economy 9, Combat 7, Stat 7, Geodata 9, Planner 9, Wish 11), 4,699 rule claims across 6 projects; 0 unlisted, 0 unaudited | `python3 verification/c4/check-theorem-audits.py --check` |
| D2 data baseline | 195 source files match `d2-baseline.json` | `node verification/c4/data-audit/check_item_inventory_integrity.mjs --check` |
| Depth closure | 316/316 rules at target; 0 not-modeled, 0 below-target | `node verification/c4/gen-depth-matrix.mjs --check` + `python3 verification/c4/check-depth.py --check` |

**Limits.** f64/continuous/RNG rules (depth C) keep bit-exact double/RNG behavior vector-tested; data rules (depth D) keep individual data rows vector/data-audited rather than formalized; runtime handlers, SQLite transactions, packets, timers and parked runtime slices remain open/partial and issue-linked. D-rule data inventory: 28 rules target D (D2 3, D5 1, D6 5, D7 18, D8 1); 28 carry `dataEvidence` and 28 carry `dataAudit`. Recorded residuals include the D4/D5 revive f64-vs-rational `respawn_hp` mismatch (36 in `maxHp` 1..2000; oracle vectors restricted to agreeing values, `restart.revive_state#4`), the weight penalties canonical-vs-frozen split (`weight.penalty_grade_and_effects#2`; `#3` is the explicit refinement ceiling, not a regen edge), D3b modifier-family/abnormalMask/relogin gaps, the D7 legacy `validate-deliver-no-takes` outlier and component-scope proofs (servitor, warehouse deposit fee, shop sell price). Explicit ceilings and Goal v9 runtime handoffs are itemized in `verification/c4/reference-arbitration.md` (Goal v9 residual closure) and `verification/c4/gap-report.md` §15: caster-stat/WIT restore detail, actor-Expertise-on-pets, servitor binary scope, parser token name, weight client/emulator gates, Enchant/Siege partials, weight refinement ceiling, death/party Aeneas deferral to Goal v13, plus runtime follow-ups under linked issues. See `verification/c4/gap-report.md` section 13 for residuals and audit status.

**Commands.**

```bash
bash verification/check-proofs.sh c4-spec        # 5045 theorem audits
bash verification/check-proofs.sh c4-refinement  # 68 theorem audits
python3 verification/c4/check-theorem-audits.py --check
python3 verification/c4/check-coverage.py --check
node verification/c4/gen-depth-matrix.mjs --check
python3 verification/c4/check-depth.py --check
node verification/c4/gen-oracle-vectors.mjs --check
python3 verification/c4/check-citations.py --check
node verification/c4/gen-crosscutting-catalog.mjs --check
python3 verification/c4/check-jsref-symbols.py --check
node verification/c4/data-audit/check_item_inventory_integrity.mjs --check
node verification/c4/check-reference-status.mjs --check
node verification/c4/check-runtime-target-matrix.mjs --check
node verification/c4/check-runtime-target-matrix.mjs --selftest
# selftests: matrix and reference-status (counts in their --selftest output)
```
