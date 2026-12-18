# Verification coverage report — 8 promoted verified cores (EXP progression, C4 rules, economy, combat, stat, geodata, planner, wish)

This report is deliberately explicit about what is machine-proven, what is only tested, and what is
outside the Aeneas scope. No claim below is stronger than the linked theorem or test.

## 0. Scope overview

| Verified crate | Lean crate | Theorems | Report section | Runtime wiring summary |
|---|---|---|---|---|
| `crates/l2-progression-verified` | `crates/l2-progression-lean` | 13 | §1–§5 | Kill/party/death/quest-commit/persistence/living-world EXP paths call the verified helpers (`resolve_exp_progression` / `level_for_experience`). |
| `crates/l2-c4-rules-verified` | `crates/l2-c4-rules-lean` | 20 | §6 | Re-exported by `l2-c4-rules-core`; called by stat/enchant/price/weight rule paths (see §6.3). |
| `crates/l2-economy-verified` | `crates/l2-economy-lean` | 9 (8 functions + 1 composition) | §7 | Called by `l2-persist-core` (Adena/stack) and `l2-server` (enchant, warehouse/persistence; see §7.3). |
| `crates/l2-combat-verified` | `crates/l2-combat-lean` | 7 | §9.1 | `l2-matchup-core` calls `whole_pull` / `clamp_hit_chance_permille`; `l2-hot-combat-core` calls `clamp_hit_chance_permille` / `melee_reflection_split`; the other functions are exact discrete specs (see §9.1). |
| `crates/l2-stat-verified` | `crates/l2-stat-lean` | 7 | §9.2 | All six verified functions are called by `l2-stat-core`. |
| `crates/l2-geodata-verified` | `crates/l2-geodata-lean` | 9 | §9.3 | All seven verified functions are called by `l2-geodata-core` (used by `l2-server` geodata paths). |
| `crates/l2-planner-verified` | `crates/l2-planner-lean` | 9 | §9.4 | All seven verified functions are called by `l2-planner-core` (bot/planner runtime). |
| `crates/l2-wish-verified` | `crates/l2-wish-lean` | 11 | §9.5 | `l2-wish-core` calls `allocate_item_stock`, `ceil_batches`, `command_draws`, `merge_used_bound` and `merged_branches`; other specs are tested-only (see §9.5). |
| `crates/l2-c4-spec-lean` | `crates/l2-c4-refinement-lean` | 5,437 spec + 105 refinement (15 modules) | §8 | Hand-written C4 reference spec (no Aeneas/Mathlib) for exact integer/rational and abstract models across D1–D8 (module lists in §8.5), plus the Aeneas refinement bridge for the discrete progression, economy, enchant, geodata, shop-price, siege-delay, warehouse, weight-penalty, servitor-table and stat-hard-cap kernels; f64/RNG/SQL runtime formulas remain tested-only via `verification/c4/oracle-vectors/`. Goal v14 current truth is §8.10. |

Sections 1–5 below are the EXP-progression report (kept verbatim from the phase-1 verification
work); §6 covers `l2-c4-rules-verified`, §7 covers `l2-economy-verified`, §8 covers the C4
clean-room reference model, and §9 covers the five promoted prototype pairs. All eight Aeneas/Lean
proof pairs are gated by `verification/verify.sh` and `.github/workflows/lean-verification.yml`.

**Authoritative JS reference:** the commit immediately before the native Rust cutover
(`2dc729593^`, also `b7df731ac`) is the reference for behavior; the older snapshot `559c85a0b`
predates later C4 rule fixes. In particular, the latest pre-cutover `DeathExperience` delegates the
death EXP rate to `C4RulesNative.deathExpLossBps` (10% / 7% / 4% level brackets, quartered in clan
war / Seven Signs festival), while `559c85a0b` still had the older linear `6.5 - 0.07 * level` taper.
The C4 brackets are canonical (see §6.2).

## 1. Proven in Lean 4 (Aeneas-extracted from `crates/l2-progression-verified/src/lib.rs`)

All 13 theorems are in `crates/l2-progression-lean/ProgressionLean/Proofs.lean`, build with Lean
4.36.0, contain no `sorry`/`admit`, and depend only on the standard axioms `propext`,
`Classical.choice`, `Quot.sound` (audited by `ProgressionLean/CheckAxioms.lean` and
`verification/check-proofs.sh`).

| Rust function | JS reference (`ProgressionCap.js` @ `b7df731ac`) | Theorems | Proven properties |
|---|---|---|---|
| `effective_level_cap(max_level, content_cap)` | `effectiveLevelCap` | `effective_level_cap_spec`, `effective_level_cap_c4` | Total for all `u32`; result `= min(max, content)`; `<=` both bounds. For valid C4 config `1 <= content <= max <= 78`, result `= content` and `1 <= result <= 78`. |
| `clamp_level(level, cap)` | `clampLevel` | `clamp_level_spec` | For `cap >= 1`: `1 <= result <= cap`; in-range levels are unchanged; result is always one of `1`, `level`, `cap`; total for all `u32`. |
| `maximum_allowed_experience(cap_level, thresholds)` | `maximumAllowedExperience` | `maximum_allowed_experience_spec` | `none` iff `cap >= table.length`; `some m` iff in bounds, with `m = table[cap] - 1` (saturated at 0) and `m <= table[cap]`. |
| `clamp_total_experience(total, max_allowed)` | `clampTotalExperience` | `clamp_total_experience_spec` | Result `= min(total, max_allowed)`, `<=` both inputs, and equals one of them; total for all `u64`. |
| `apply_exp_award(current, requested, max_allowed)` | `applyAward` | `apply_exp_award_spec` | `accepted <= requested`; `accepted + discarded = requested` (exact conservation); `total <= max_allowed`; `total >= min(current, max_allowed)` (no EXP loss below the cap); `total = current + accepted` or the cap with `accepted = 0`; if `current <= max_allowed`: `total >= current`, `total = current + accepted`, `accepted = min(requested, max_allowed - current)`; if `current + requested <= max_allowed`: exact full award (`discarded = 0`); if `max_allowed < current + requested`: total clamps to `max_allowed`; overflow-free for all `u64` (checked subtraction and saturating add). |
| `level_for_experience(total, fallback, cap, thresholds)` (loop + wrapper) | `levelForExperience` | `level_for_experience_loop_spec`, `level_for_experience_spec` | Under valid C4 assumptions (`1 <= cap`, `cap < table.length`, `table[0] = 0`): result in `[1, cap]`; clamped value `= min(total, table[cap] - 1)`; result is the highest level whose threshold is `<=` value; no higher level qualifies (`value < table[l-1]` for `result < l <= cap`); cap clamp: if `value >= table[cap-1]` then result `= cap`; fallback is clamped to `[1, cap]`; the search loop is proven terminating with a decreasing measure and a loop invariant; no overflow/panic. |
| `level_for_experience` (monotonicity) | `levelForExperience` monotone in EXP | `level_for_experience_monotone` | For the same fallback/cap/table under the same valid-C4 assumptions, `total1 <= total2` implies `result1 <= result2` (raising EXP never lowers the level; multi-level jumps are allowed). |
| `resolve_exp_progression(current, requested, current_level, cap, thresholds)` | `applyAward` + `levelForExperience` call pair | `resolve_exp_progression_spec` | All award properties above, explicitly: `accepted <= requested`, `accepted + discarded = requested`, `total <= max_allowed`, `total >= min(current, max_allowed)`, `total = current + accepted` or the cap with `accepted = 0`, `accepted = min(requested, max_allowed - current)` under `current <= max_allowed`, exact full award when it fits, and over-cap clamp `max_allowed < current + requested -> total = max_allowed`; plus resolved level in `[1, cap]`, threshold consistency of the new total, no higher qualifying level and cap clamp; single call for runtime EXP grant paths. |

Valid-C4 assumptions in the theorems are explicit Lean hypotheses, not axioms: `1 <= cap`, `cap < table.length`, and `table[0] = 0`. The C4 data itself (80 entries, `table[0] = 0`, strictly increasing thresholds, `table[78] = 2099275834`, `table[79] = 4200000000`) is checked by `c4_experience_table_invariants` in `tests/js_parity.rs`.

### Loop proof note

`level_for_experience` scans `0..cap` and keeps the highest matching level, matching the JS
downward scan on valid tables. `level_for_experience_loop_spec` is a full loop proof using
`loop.spec_decr_nat` with measure `cap - i`; the invariant records the current bound, the match
status (fallback or highest match so far), and the "no unprocessed match above result" property.

## 2. Tested only (not formally proven)

| Area | Evidence | Why not proven |
|---|---|---|
| Integer core vs JS parity | `tests/js_parity.rs`: 20,471 golden vectors generated from `ProgressionCap.js` @ `b7df731ac` on the real C4 table (caps 1..=78, thresholds +/-1, cap boundaries, fallbacks, multi-level jumps) | The proofs are about the Rust functions; JS parity is empirical over the generated matrix (regenerated/checked by `verification/gen-js-vectors.mjs --check`). |
| Award/level property sweep | `award_and_level_invariants_hold_on_c4_table`: caps 1..=78 x boundary totals x requests, conservation, monotonicity, cap clamp, `u64::MAX` saturation | Exhaustive-looking but finite sample; the general statements are the Lean theorems in section 1. |
| Base EXP formula `level^2 * exp_mod * max_hp_mul` | `crates/l2-cold-world-core/src/rewards.rs` (`progression_for_fight`); QA fixture `crates/l2-server/tests/fixtures/c4_parity_vectors.json` + consumer `crates/l2-server/tests/c4_parity_vectors.rs` (QA regression-matrix suite): `exp.acquiredExp` is consumed by `exp_acquired_base_vectors_match_cold_progression`; `exp.gremlin`/`exp.realDataMobs` are metadata/source rows whose real-data expectations are embedded in `exp.acquiredExp`/`exp.mobRewards`/`exp.soloKill`; `exp.table`/`exp.progressionCap` are consumed by `exp_table_and_level_boundary_vectors_match_rust` and `exp_progression_cap_vectors_match_rust` | `f64` multiplication with fractional `exp_mod`; Aeneas has no usable `f64` model (see section 3). Runtime values are not covered by the verified integer core. |
| Level-gap factor `(5/6)^(gap - 5)` for `gap > 5`, else `1` | `crates/l2-cold-world-core/src/rewards.rs` (`mob_experience_rewards`), `exp_gap_factor`; JS `MobExperience.gapFactor`; QA vectors `exp.gapFactor` (11 cases) and `exp.mobRewards` (49 cases, fractional gaps, zero/negative clamp) consumed by `exp_mob_reward_vectors_match_rust` | `f64` `powf` is an uninterpreted external in Aeneas (proof would use `sorryAx`/an axiom). Keeping exact JS rounding parity requires `f64`; an integer/fixed-point replacement was evaluated and rejected (section 3). |
| `expRate` / `spRate` / preset multipliers, `EffectStats expMul`, `Math.round` of the awarded EXP/SP | Runtime award path; QA vectors `exp.soloKill` (11 cases, full JS ordering `level^2 -> gap -> solo share round -> share*rate*expMul`) consumed by `exp_solo_kill_rate_vectors_match_rust`; `exp.party.cutoff` (10 cases + `validIndexes`) consumed by `exp_party_cutoff_vectors_match_rust`, and `exp.party.bonus` (9) + `exp.party.shares` (5) consumed by `exp_party_bonus_and_shares_vectors_match_rust` via `l2-party-core::{party_bonus, valid_member_indexes, comp_shares_experience, shares_for_levels}` (runtime party split in `crates/l2-server/src/game_server/party_rewards.rs` applies `kill_base_rewards` -> `shares_for_levels` -> `scale_kill_reward`, sends `SystemMessage 361` once to the killer on an eligible overhit, washes karma per member via `apply_karma_wash_after_exp_gain`, and reuses `apply_level_up_sequence`/`send_exp_change_actor_refresh`); generator `scripts/testing/generate-c4-parity-vectors.js`, provenance `docs/testing/c4-parity-vectors.md` | `f64` rate math and rounding; outside the integer core. |
| SP addition (no cap) | Runtime saturating add | No cap/level semantics in `ProgressionCap`; SP conservation is trivial `saturating_add` and not included in this crate. |
| Runtime wiring (kill, party, death, quest-commit, persistence, living-world) | Merged `pmbstyle/L2Solo#419` (`67f4cf07f`): `crates/l2-server/src/game_server/progression.rs` calls `effective_level_cap` + `resolve_exp_progression` in `grant_kill_experience` (implementation commits 1c0f6d040 / 8f213dc60 / 78c9ef9fa / 33019e2e3). `party_rewards.rs` and `living_world.rs` call `resolve_exp_progression`; `death.rs` calls `level_for_experience`; `persistence.rs` calls both for the quest commit/level paths. | Runtime calls the verified core instead of duplicating cap/award/level logic. |

## 3. Aeneas blocker for `f64` (reproducible evidence)

Probe: a pure crate with `gap_float(gap: f64) -> f64 { if gap > 5.0 { (5.0_f64 / 6.0_f64).powf(gap - 5.0) } else { 1.0 } }`,
extracted with the same pinned Charon/Aeneas. Result:

```text
[Warn] Could not translate the body of function ... gap_float because of previous error
axiom std.f64.F64.powf : F64 -> F64 -> Result F64
def gap_float (gap : F64) : Result F64 := do
  sorry
```

An extracted `sorry`/axiom is not acceptable, so `f64` functions are excluded from the proven
scope. This is why the verified crate is pure integer and why the runtime keeps `f64` for base EXP,
gap factor, rates and rounding.

### Why no integer/fixed-point substitute was wired

Evaluated on the reachable integer gaps `k = 0..77` (killer/target levels 1..78), reproducible with
`node verification/f64-parity-probe.mjs`:

- Exact rational `5^k / 6^k` converted to `f64` (BigInt) differs from JS `(5/6)^k` in 75 of 78 gaps
  `k = 0..77`; the only matching `k` are `0`, `1` and `3` (for example `k = 2`:
  `0.6944444444444445` vs `0.6944444444444444`). Over the gaps with `k >= 2`, that is 75 of 76
  differ; `k = 3` is the sole `k >= 2` match (`(5/6)^3 = 125/216 = 0.5787037037037037`, identical
  in JS and in the BigInt-rational conversion).
- Fixed-point gap factor at 1e12 precision with `Math.round(exp * factor)`: 5,560 mismatching
  outcomes out of 885,732 sampled `(gap, exp)` pairs (for example `gap = 1`, `exp = 15`: 13 vs 12).
- `k = 2..77` count note: `k = 3` is bit-identical under both methods, so counting it as a mismatch
  would overstate the rational discrepancy by one (the probe prints the matching set explicitly).

So a fixed-point/rational gap helper cannot guarantee bit-exact JS parity; replacing the runtime
formula would change reward rounding and still leave parity tested-only. The honest split is:
integer award/cap/level logic proven here; `f64` base/gap/rate math left in runtime and marked
tested-only. This decision is coordinated with exp-fix and the test program.

## 4. Out of Aeneas scope (not proven here)

- Config parsing/validation (`General.maxLevel`, `expRate`, planned `Progression.contentCap`) and the
  valid-C4 guard `cap < table.length`.
- Loading `data/Templates/Experience/experience.json` and NPC reward/base-EXP data.
- SQLite persistence of `level`/`exp`/`sp`, `CharacterWriteQueue`, relogin behaviour.
- Level-up side effects: stat/vital recalculation, skill learning, packets (`UserInfo`,
  `StatusUpdate`, `SystemMessage`/`ConsoleText`), death EXP loss, karma, party/raid split.
- `f64` combat/stat/gap/base formulas and continuous expected-hit/expected-cost math (the promoted
  pairs cover separate integer stat/combat/geodata/planner/wish primitives; see §9 and
  `crates/README.md`).

## 5. Known limitations and follow-ups

1. `maximum_allowed_experience` returns `None` when `cap >= table.length`; JS throws in that case.
   Callers must validate `cap < table.length` (C4: `cap <= 78` with the 80-entry table).
   `level_for_experience` degrades a missing upper bound to a zero EXP cap instead of panicking;
   with a valid C4 table this branch is unreachable.
2. `level_for_experience` treats a missing threshold index as 0 (matching JS `|| 0`); this differs
   from a hypothetical strict table error but matches the reference for all valid configs.
3. Note: the proof is for the integer core only. Runtime call sites must actually call
   `resolve_exp_progression` / `apply_exp_award` / `level_for_experience`; the kill, party-kill,
   death, quest-commit/persistence and living-world paths now call the verified helpers, and the
   rebased verification branch no longer duplicates the crate source files (they are in the base).
   Admin set-level and any remaining cold paths that do not call the helpers are not claimed as wired.
4. Follow-ups: align any remaining admin set-level path with the same helpers; keep
   `Progression.contentCap` validation covered by runtime config tests. The QA parity consumers for `exp.soloKill` and
   `exp.progressionCap` are now in `crates/l2-server/tests/c4_parity_vectors.rs`
   (`exp_solo_kill_rate_vectors_match_rust`, `exp_progression_cap_vectors_match_rust`).

Note on QA parity suite: the `c4_parity_vectors.json` / `c4_parity_vectors.rs` files are part of this
repository's QA regression program (the QA regression-matrix change). Consumers in
`crates/l2-server/tests/c4_parity_vectors.rs` are `exp_mob_reward_vectors_match_rust`,
`exp_acquired_base_vectors_match_cold_progression`, `exp_table_and_level_boundary_vectors_match_rust`,
`exp_party_cutoff_vectors_match_rust`, `exp_party_bonus_and_shares_vectors_match_rust`
(via `l2-party-core`; the native party split/quest-credit/overhit/karma path is in
`crates/l2-server/src/game_server/party_rewards.rs` + `kill_rewards.rs`, reusing the
same `kill_base_rewards`/`scale_kill_reward`/`take_overhit_input`/karma helpers as
the solo pipeline),
`exp_solo_kill_rate_vectors_match_rust` and `exp_progression_cap_vectors_match_rust`;
`exp.gremlin` and `exp.realDataMobs` are metadata/source
rows whose real-data expectations are embedded in `exp.acquiredExp`, `exp.mobRewards` and
`exp.soloKill`. Our 20,471-row `js_progression_vectors.tsv` is the broad authoritative integer-core
matrix; the QA fixture is the compact end-to-end float/integer golden set (no duplicate consumers
are planned).


## 6. C4 rules — `l2-c4-rules-verified` / `crates/l2-c4-rules-lean`

The Lean 4 model `crates/l2-c4-rules-lean/C4Lean/L2C4RulesVerified.lean` is Aeneas-extracted from
`crates/l2-c4-rules-verified/src/lib.rs` and drift-checked byte-for-byte by
`verification/extract-lean.sh c4-rules --check`. It contains no `sorry`/`admit` and no non-standard
axioms. All 20 theorems live in `C4Lean/Proofs.lean`, are audited by `C4Lean/CheckAxioms.lean`
(`verification/check-proofs.sh c4-rules`), and depend only on `propext`, `Classical.choice`,
`Quot.sound`.

### 6.1 Proven in Lean 4

| Rust function | Theorem(s) | Proven properties |
|---|---|---|
| `clamp_crit_rate` | `clamp_crit_rate_spec` | Result always in `[0, 500]`; total for all `i32`. |
| `clamp_patk_spd` / `clamp_cast_spd` / `clamp_run_spd` | `clamp_patk_spd_spec`, `clamp_cast_spd_spec`, `clamp_run_spd_spec` | Result always in `[1, 1500]` / `[1, 1999]` / `[0, 250]`; total. |
| `clamp_base_stat_index` | `clamp_base_stat_index_spec` | Result in `[1, 99]`; input `≤ 1` maps to `1`; input `≥ 99` maps to `99`; every strictly interior input passes through unchanged (`1 < stat_val < 99 → idx = stat_val.toNat`). |
| `death_exp_loss_bps` | `death_exp_loss_bps_spec` | Exact C4 death EXP loss in basis points: `1000` (L1–19), `700` (L20–39), `400` (L40+); clan-war/festival quartering = `floor(base/4)` → `250` / `175` / `100`; always `≤ 1000` bps. Matches the canonical C4 reference / latest pre-cutover `C4RulesNative.deathExpLossBps` (NOT the older linear taper in `559c85a0b`). |
| `death_exp_loss` | `death_exp_loss_spec` | Exact C4 death EXP loss from a level interval and bps rate: the theorem post pins the exact value `loss = (interval*2*bps + 10000) / 20000` (equal to `floor((2*interval*bps + 10000)/20000)` = `Math.round(interval * bps / 10000)`, so exact half-up ties round up; e.g. level-2 interval 295 at 10% gives 30), together with `loss ≤ interval` and the rounding bracket; returns `none` exactly when `bps > 10000` or `interval > 900_000_000_000_000` (safe `u64` bound; the largest C4 level interval is 360,000,000). Combined with `death_exp_loss_bps` this proves the full interval + bracket + rounding model; parity over all 78 levels × {normal, quarter} matches the latest pre-cutover JS for 156/159 cases (8 exact .5 ties included), pinned by `c4_reference_vectors.json` `deathExp` + `c4_reference_vectors.rs`. |
| `weight_penalty_grade` | `weight_penalty_grade_spec`, `weight_penalty_grade_thresholds` | Grade `≤ 4`; grade `0` when load or capacity is zero; grade `4` when `load ≥ max_load`; exact thresholds via cross-multiplied integer arithmetic: grade 0 ↔ `2L < M`, grade 1 ↔ `M ≤ 2L ∧ 3L < 2M`, grade 2 ↔ `2M ≤ 3L ∧ 5L < 4M`, grade 3 ↔ `4M ≤ 5L ∧ L < M`, grade 4 ↔ `M ≤ L` (50% / 66.7% / 80% / 100% boundaries). |
| `weight_penalty_run_spd_pct` / `weight_penalty_regen_pct` | `weight_penalty_run_spd_pct_spec`, `weight_penalty_regen_pct_spec` | Movement multiplier is always one of `{100, 50, 0}`; regeneration multiplier is always one of `{100, 50, 10}`; both `≤ 100`. (Exact grade→value mapping is pinned by the parity vectors and the crate unit tests.) |
| `weight_penalty_blocks_combat` / `weight_penalty_blocks_move` | `weight_penalty_blocks_combat_spec`, `weight_penalty_blocks_move_spec` | Combat blocked iff `grade ≥ 3`; movement blocked iff `grade ≥ 4`. |
| `default_weapon_enchant_chance_pct` | `default_weapon_enchant_chance_spec` | `66` for fighter weapons, `40` for magic weapons. |
| `servitor_exp_penalty_pct` | `servitor_exp_penalty_spec` | Always `≤ 90` and always one of the canonical values `{0, 5, 10, 15, 30, 90}` (provenScope component: the exact skill-id mapping is vector/data-audited, not theorem-pinned). |
| `henna_slots_for_lineage_len` | `henna_slots_spec` | Always `≤ 3`; `0` for lineage length `≤ 1`, `2` for length `2`, `3` for length `≥ 3`. |
| `henna_cancel_fee` | `henna_cancel_fee_spec` | Fee is exactly `wear_fee / 5` and never exceeds the wear fee. |
| `raid_curse_applies` | `raid_curse_applies_spec` (plus proved helper `i32_saturating_add_eq`) | For boss levels where the saturating add cannot clamp (`boss ≤ i32::MAX - 8`), applies exactly iff `attacker_level > boss_level + 8`; total for all `i32`. |
| `npc_buy_price` | `npc_buy_price_spec` | Non-positive base price maps to `0`; positive base price yields `1 ≤ price ≤ base`; total for all `i64` (provenScope component: the exact quotient is vector/test-pinned). |

`provenScope` on the 33 proven/refined rules/rows records theorem scope (30 `full`, 3 `component`; no `bounds` scope remains after M5); the proof-scope table in `verification/c4/README.md` lists the governance-pass 14 proven rules, while final per-rule scope is authoritative in `rule-registry.json` and `coverage-matrix.json`.

### 6.2 Tested only / not formally proven

| Area | Evidence | Why not proven |
|---|---|---|
| `base_stat_bonus_pct` table lookups (6 stats × values 1..99) | Crate unit tests (`canonical_base_stat_tables_match_c4_landmarks`), the index-bounds theorem above, C4 reference tables cross-checked against public C4 reference data (all 594 entries; embedded reference data, not an independent derivation), and C4-reference vectors `baseStatBonus` in `c4_reference_vectors.json` (see `c4-parity-vectors.md` §5) | Aeneas extraction includes the 600-entry `[i16; 100]` tables, but a Lean table-value proof over array literals is heavy; the value table is data, not arithmetic logic. |
| `weapon_enchant_patk_bonus` / `weapon_enchant_matk_bonus` / `armor_enchant_def_bonus` exact scaling | Crate unit tests (`enchant_scaling_handles_1h_2h_and_bow`), behavior-equivalence regression test `enchant_scaling_matches_original_saturating_semantics` over overflow-edge levels, and C4-reference vectors `enchantScaling.patk` / `enchantScaling.matk` / `enchantScaling.armor` in `c4_reference_vectors.json` | The extracted functions are axiom-free (the previous `i32::saturating_mul` external was removed by a behavior-identical i64+clamp refactor in `l2-c4-rules-verified/src/lib.rs`), but their cast/overflow reasoning is currently covered by tests and vectors, not by a Lean theorem; a follow-up can prove the exact `min(steps * per_step, i32::MAX)` formula. |
| `base_stat_bonus_pct` totality/bounds in Lean | Index argument proven in `[1, 99]`; extraction has no axiom/sorry; crate unit tests, the C4 reference cross-check and C4-reference vectors cover every table row | The post-index value bound needs a table-range lemma over the extracted arrays (follow-up; not claimed). |
| `base_stat_mod`, `enchant_stat_bonus`, `is_magic_weapon`, `calc_skill_effect_success_rate`, `calc_resurrect_restore_pct`, `debuff_stat_resist_multiplier`, `magic_resist_outcome`, etc. in `l2-c4-rules-core` | Crate unit tests + parity vectors in `c4_parity_vectors.rs` | These are `f64` wrappers / catalog lookups (Aeneas `f64` blocker, §3); the integer rules they call are the verified functions above. |

### 6.3 Runtime wiring

- `l2-c4-rules-core` re-exports every verified rule and calls the verified primitives at runtime:
  `base_stat_mod` → `base_stat_bonus_pct`; `enchant_stat_bonus` → `weapon_enchant_patk_bonus`,
  `weapon_enchant_matk_bonus`, `armor_enchant_def_bonus`; `npc_buy_price` and the stat clamps
  are re-exported. The weight-penalty grade is **not** currently routed through the verified
  integer helper: `stat_sources.rs::weight_penalty_grade_for` calls the duplicate f64
  `l2-bot-party-core::party_loot_pvp::weight_penalty_grade`, while run-speed/regen helpers come
  from `l2-c4-rules-core` (D2-7, issue 340; stay tested-only).
- `l2-hot-combat-core` calls `clamp_patk_spd` / `clamp_cast_spd` / `clamp_run_spd` for hard caps;
  `l2-server` calls `armor_enchant_def_bonus` from packet/stat assembly and `npc_buy_price` from
  `shop.rs`; `l2-bot-party-core::party_loot_pvp` mirrors the weight-penalty thresholds for the
  pre-cutover C4 float API.
- `death_exp_loss_bps` and `death_exp_loss` are the designated canonical helpers for the death-penalty
  track (level brackets + interval/rounding); they have C4-reference vector consumers and the runtime
  death-penalty runner wiring is a follow-up tracked in the death/PvP item. No claim of runtime wiring
  is made here until that lands.
- All verified exports are covered by the crate unit tests, the C4 parity and C4-reference vector
  consumers (`crates/l2-server/tests/c4_parity_vectors.rs`, `c4_reference_vectors.rs`) and the cargo
  workspace build.

### 6.4 Limitations

1. The Lean proofs cover the integer rule functions; table data (base-stat bonus arrays, magic
   weapon ID list) and `f64` formatting/presentation stay tested-only. The base-stat tables are
   embedded canonical C4 reference data cross-checked against the reference for all 594 entries;
   they are not independently derived by the vector generator.
2. `raid_curse_applies_spec` is stated for boss levels up to `i32::MAX - 8`; larger boss levels
   saturate to `i32::MAX` and therefore never trigger the curse for an `i32` attacker (total
   behavior is still extracted and axiom-free, but the theorem does not enumerate that saturated
   case).
3. The `npc_buy_price` theorem proves total behavior, `0` for non-positive base prices and
   `1 ≤ price ≤ base` for positive base prices; it does not pin the exact quotient
   `price = max(1, base / 2)` (for example `base = 3` allows any `1..=3` in the post). The exact
   quotient/minimum behavior is pinned by crate unit tests and the `prices.npcBuyPrice` parity
   vectors, not by Lean.
4. `death_exp_loss` is proven for `interval ≤ 900_000_000_000_000` (well above the largest C4 level
   interval 360,000,000); larger inputs return `none` by design to avoid `u64` overflow.
5. The generated Lean model is larger than the progression model (600-entry tables); extraction
   drift and axiom audits run in the same path-filtered workflow, never in normal `cargo test`.

## 7. Economy / inventory / enchant — `l2-economy-verified` / `crates/l2-economy-lean`

The Lean 4 model `crates/l2-economy-lean/EconomyLean/L2EconomyVerified.lean` is Aeneas-extracted
from `crates/l2-economy-verified/src/lib.rs` and drift-checked by
`verification/extract-lean.sh economy --check`. It contains no `sorry`/`admit` and no non-standard
axioms. All 9 theorems live in `EconomyLean/Proofs.lean`, are audited by
`EconomyLean/CheckAxioms.lean`, and depend only on the standard axioms. Eight theorems are about
the eight public Rust functions; the ninth (`deposit_then_withdraw_spec`) is about
`deposit_then_withdraw`, a Lean-defined composition helper built from the verified deposit and
withdraw functions (not a Rust export).

### 7.1 Proven in Lean 4

| Rust function | Theorem(s) | Proven properties |
|---|---|---|
| `transfer_adena` | `transfer_adena_spec` | Never panics/overflows; whenever it returns `some res`: exact Adena conservation (`from + to`), strict progress on both sides, and both balances stay `≤ MAX_ADENA` (2,147,483,647). Rejections return `none`. |
| `split_stack` | `split_stack_spec` | No underflow; `some res` ⇒ exact item conservation, non-empty take (`0 < second`), strict progress, both parts `≤ MAX_STACK`. |
| `merge_stacks` | `merge_stacks_spec` | No overflow; `some res` ⇒ exact conservation, destination `≤ max_stack` and `≤ MAX_STACK`, monotonic fill (`dst ≤ first`), no item creation (`second ≤ src`). |
| `warehouse_deposit_fee` | `warehouse_deposit_fee_spec` | `some fee` ⇒ `fee = slot_count * 30` Adena and `fee ≤ MAX_ADENA`; overflow returns `none`. |
| `warehouse_deposit` | `warehouse_deposit_spec` | No overflow/underflow; `some res` ⇒ exact item conservation (`inv_item + wh_item`), exact fee accounting (`inv_adena + fee = st.inv_adena`), warehouse Adena untouched, and both Adena balances (`inv_adena`, `wh_adena`) and both item stacks stay within `MAX_ADENA` / `MAX_STACK`. |
| `warehouse_withdraw` | `warehouse_withdraw_spec` | No overflow/underflow; `some res` ⇒ exact item conservation, both Adena balances untouched and within `MAX_ADENA`, both item stacks within `MAX_STACK`. |
| `apply_enchant` | `apply_enchant_spec` | No `u16` overflow; `some res` ⇒ result level `≤ MAX_ENCHANT_HARD_LIMIT` (32,767); safe zone (`level < safe_level`) never breaks and increments by one; blessed scrolls never break; a broken item always resets to `+0`. |
| `deposit_then_withdraw` (Lean-defined composition helper, not a Rust export) | `deposit_then_withdraw_spec` | Two-step deposit→withdraw never panics and conserves total items and Adena fee accounting across both atomic transactions. |
| `siege_mass_teleporter_delay_ms` | `siege_mass_teleporter_delay_spec` | Delay is 30,000 ms normally and 480,000 ms when every Life Control Tower is destroyed. |

The economy theorems prove component properties of the final economy rules (`warehouse.deposit_fee` is classified `proven` with `component` scope; the remaining economy rules are `refined`/`full` with the same clean-room theorems plus Aeneas refinement): `transfer_adena_spec` and `split_stack_spec`/`merge_stacks_spec` prove conservation, strict progress and bounds (exact result/refusal iff is vector/test-pinned); `warehouse_deposit_fee_spec` proves `slot_count * 30 <= MAX_ADENA` on success; `warehouse_deposit_spec`/`warehouse_withdraw_spec`/`deposit_then_withdraw_spec` prove conservation, fee accounting, caps and round-trip conservation (exact transitions/validity iff and SQL runtime are vector/runtime-tested); `apply_enchant_spec` proves the no-overflow/safe-success/blessed-no-break/break-to-zero branches (the reject condition and exact non-safe/non-blessed break mapping are vector/test-pinned).

### 7.2 Tested only / not formally proven

| Area | Evidence | Why not proven |
|---|---|---|
| Enchant roll probabilities (weapon 66%/40%, armor 52%, accessory 54%) and item destruction/breakage probability | `l2-c4-rules-verified` chance constants + crate unit tests; `c4_reference_vectors` `enchantScaling.chance` + `c4_parity_vectors` caps; runtime `EnchantItem` tests | Probability rolls and RNG wiring are runtime concerns; `apply_enchant` proves the deterministic post-roll state transition. |
| Full warehouse/persistence flow (SQLite rows, fee charging, trade escrow, stack serialization) | `l2-persist-core` tests, `l2-server` persistence tests, and `c4_reference_vectors.json` `economy` vectors (transfer/split/merge/fee/deposit/withdraw/enchant) | Persistence/transaction wiring is outside pure integer core; the core is called by the runtime and proven here. |
| `MAX_ADENA` / `MAX_STACK` wire caps as protocol encoding limits | Unit tests + protocol tests | The constants and their use in the verified core are proven; protocol encoder behavior is covered by protocol tests. |

### 7.3 Runtime wiring

- `l2-persist-core` (`codec.rs`, `cow_store.rs`) calls `transfer_adena`, `MAX_ADENA` and `MAX_STACK`
  for persisted wallet/item transfers and validation.
- `l2-server/src/persistence.rs` calls `merge_stacks`, `split_stack`, `warehouse_deposit_fee`,
  `MAX_ADENA` and `MAX_STACK`; `l2-server/src/game_server/enchant.rs` calls `apply_enchant`.
- `l2-server/src/warehouse_limits.rs` (pure, zero-dependency) owns the C4 personal warehouse
  capacity, inventory capacity, clan-warehouse ExStorage field, ExStorageMaxCount composition and
  deposit/withdraw admission helpers. `persistence.rs` (`tx_inventory_slot_limit`,
  `warehouse_deposit_batch`, `warehouse_withdraw_batch`), `warehouse.rs`, `private_store.rs`
  (`send_ex_storage_max_count`) and `packets.rs` (`inventory_limit`) call these helpers; INI
  parsing, `i32` skill reads and SQLite row counts remain tested-only. The
  `warehouse_deposit`/`warehouse_withdraw` SQL reimplementation gap in D2-7 (issue 340) is unchanged.
- `l2-c4-rules-verified` and `l2-economy-verified` are workspace members compiled by normal
  `cargo test --workspace`; the Lean crates are isolated from Cargo.

### 7.4 Limitations

1. `warehouse_deposit_fee_spec` proves the fee formula for the C4 per-line fee of 30 Adena; a future
   C4 config override would need the constant parametrized and re-proven.
2. `apply_enchant` models one scroll step; multi-step/enchant-table orchestration and the
   `safe_level`/max-level policy source (catalog + config) remain runtime-tested.
3. The generated extracted model includes trait-impl boilerplate (`Clone`/`Debug`/`PartialEq`)
   that is not part of the proven surface.

## 8. C4 clean-room reference model — `l2-c4-spec-lean` / `l2-c4-refinement-lean` / `verification/c4`

> **Current truth:** Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization (complete/maximal; ready for Goal v15 one-pass clean-core runtime) is **§8.10** below. Subsections §8.1–§8.9 are historical pass records/snapshots; their counts and runtime-handoff wording are retained as historical evidence and superseded by §8.10.

### 8.1 Proven in Lean 4

`crates/l2-c4-spec-lean` is a hand-written Lean 4.36 specification (no Aeneas, no Mathlib) of the C4 reference rules across D1–D8 for exact integers/rationals and abstract f64/RNG/data models: progression/rewards/party/death/resurrection/quest/karma/PvP/drops, D2 items/inventory/enchant/craft/store/trade/economy/warehouse, D3a stats/combat/bridge kernels, D3b shots, D4 movement/restart/world-rules, D5 PvP/party, D6 clan/Social/Events/SevenSigns/Siege/Manor and quest-runtime, D7 quest/NPC/content, and D8 rounding/RNG. The historical reference-model state (Goal v12 C4 Reference Certainty Closure; Goal v11 C4 Reference Model-Sync Freeze; Goal v10 runtime-target freeze; Goal v9 reference/residual-closure counts; M5 depth baseline `ec1b426e3` plus Stage-0/v2.1 and the Goal v8/v9 reference-closure updates; see §8.6–§8.8 for snapshots and §8.10 for Goal v14 current truth) has **5,008** audited C4Spec theorems in `C4Spec/CheckAxioms.lean` (4,977 at the Goal v9 baseline plus 31 Goal v11 model-sync audits: Combat +4, Manor +27) and **62** audited refinement theorems in `crates/l2-c4-refinement-lean` (8 modules: Economy, Enchant, Geodata, Progression, ShopPrice, Siege, Warehouse, WeightPenalty); all are `sorry`/`admit`-free and use only `propext`, `Classical.choice`, `Quot.sound` or no axioms. Earlier pass counts in this report are historical snapshots; the final module/depth/P2 decomposition is in §8.5. The v2.1 Q402 correction adds three DataSchema Q402 theorems and four Q402 coin-SP vectors; the D-01/D-08 model rewrite, the ref-core closure (+33 C4Spec audits) and the D-11 closure (+28 C4Spec audits: SA +2, pet +25, weight +1) brought the v2.2 totals to 4,929 C4Spec audits / 4,618 rule theorem claims / 7,287 vectors; Goal v9 adds +48 C4Spec audits and +50 rule claims; Goal v11 model-sync adds +31 C4Spec audits (+31 rule claims) and +42 vectors (MSD-01..MSD-03 resolved; runtime/data unchanged), bringing the current totals to 5,008 C4Spec audits / 4,699 rule theorem claims / 7,343 vectors (l2-quest-core Q402 reward remains a Goal v14 clean-core follow-up). **v2.1 death/party model update:** C4Spec/DeathPenalty, Clan, Party, Eligibility, PvpParty and Config encode the internal provisional canonical death linear taper (percent=max(4,10-(level-1)/8), halfBps=max(800,2000-25*(level-1)), truncation normal/quarter, enemy/war either-direction 25% quartering, same pledge/alliance friendly, gated enemy peaceCell zero, specialZone rational multiplier, dontDecexp skip, Lucky <5 && knows with counter caveat, 10/7/4 retired) and party model (10-entry table ending 1.72, >=20 bonus-count-only exclusion, strict 3-D 1500 reward range, pool-before-bonus truncation+remainder, post-share gap/EXP-only overhit/exprate nested truncations; quest credit 2500/400 kept separate). Frozen runtime/data remain on the legacy models; D-01..D-10 are final/resolved/no-change and D-11 resolved; canonical runtime-lag mismatches are triaged in `divergence-crosswalk.json` (#295/#291/#363/#375/#387/#361) and `death.karma_item_drop` is in the 79-rule blocking set (80 at Goal v10; `magic.resist_outcome` demoted at Goal v11 with justification). **Goal v9 residual closure:** DEC-11 final Option A (Q501/Q503 both floor/truncation; pre-cutover JS Q503 round is a frozen-runtime/JS divergence, frozen adapter still rounds and is crosswalk-documented; #292); DEC-16 final-fixed (C4 alliance cap 12 clans including leader, creation level 5, 10-day create-after-dissolution, 24h oust/dismiss; public C4 guide + pinned Mobius/Lisvus defaults + four-build cross-check; later chronicles differ C1 5 / C5+ 3; independent retail certification unavailable as explicit ceiling; #349/#364); party bonus table unchanged and publicly corroborated (official C3.06 2-8 plus public C4-era before-tables 2-9 including 72%/1.72; Classic 1.1..2.0 and High Five 1.1..2.2 differ); D-07 pet fixed-split EXP+SP expMul parity closed (frozen pre-cutover runtime EXP-only is a parity divergence #322/#387; actor-Expertise-on-pets unconfirmed explicit limitation); restore-200 binary formula resolved with caster-stat/WIT detail explicit ceiling (blocking vectors unchanged; #322/#295); weight Lv4 complete server review (no grade-gated combat/quest/action check beyond Lv4 zero-speed penalty; client/emulator gates public divergence; refinement ceiling unchanged; #331/#340); shop tax-complement provenance final (system tax-take rate loaded from reference castle data script by the castle script parser; exact parser keyword/token name explicit ceiling; #317); servitor binary scope explicit ceiling (no servitor-skill-id penalty in the observed reward distributor; canonical public-emulator policy EXP-only solo / EXP+SP party; frozen blocking vectors EXP-only; #322); #143 resolved by c6394b7de (separate from valid reward-group overall>100, 11 groups max 200).
`verification/check-proofs.sh c4-spec` builds it, scans for `sorry`/`admit` and audits all
**5045** theorems in `C4Spec/CheckAxioms.lean` (only `propext`, `Classical.choice`, `Quot.sound`
or none).

| Spec module | Modeled rules | Representative proven properties |
|---|---|---|
| `C4Spec/Progression.lean` | effective cap, clamp, max allowed EXP, award accounting, level scan | `effectiveLevelCap_c4`, `applyAward_conservation`, `applyAward_full_when_under_cap`, `applyAward_clamps_over_cap`, `levelForExperience_spec`, `levelForExperience_monotone`, `maximumAllowedExperience_valid` |
| `C4Spec/Rewards.lean` | `level² * coeff`, gap `(5/6)^(gap-5)`, overhit `min(1/4, dmg/maxHp)`, round-before-rate pipeline | `calcAcquiredExpRat_natCast`, `gapFactor_of_le/gt`, `gapFactor_le_one`, `gapFactor_antitone_killer`, `overhitBonus_spec`, `adjustedExp_bounds`, `soloPipeline_order_matters` |
| `C4Spec/Party.lean` | 10-entry bonus table 1.0..1.72, >=20 bonus-count-only exclusion (low-level members stay in level^2 shares), pool-before-bonus shares, truncation + deterministic remainder, post-share gap/overshoot/rate order. Table publicly corroborated: official C3.06 patch notes 2-8 = 30/39/50/54/58/63/67% and public C4-era High Five before-tables 2-9 including 72%/1.72; Classic 1.1..2.0 and High Five 1.1..2.2 are different chronicles and not C4 canonical | `partyBonus_known`, `partyBonusWithRate_nine`, `lowLevelCount_known`, `bonusIndex_known`, `lowLevel_still_in_weightTotal`, `partyBonusForLevels_gt_nine`, `remainderCount_le_target`, `allocateShares_length`, `postShareExp_basic` |
| `C4Spec/DeathPenalty.lean` | linear taper halfBps=max(800,2000-25*(level-1)), truncation normal /20000 quarter /80000, enemy/war either-direction quartering, gated peaceCell zero, special-zone rational multiplier, [event] dontDecexp, Lucky<5, interval selection | `deathHalfBps_bounds`, `deathHalfBps_floor`, `deathHalfBps_known`, `deathExpLossRate_spec`, `deathExpLossRate_mono_interval`, `deathNoPenaltyReason_dontDecexp`, `deathNoPenaltyReason_dontDecexp_over_duel`, `deathNoPenaltyReason_lucky_skill`, `quarterPenalty_iff`, `peaceZero_iff` |
| `C4Spec/Resurrect.lean` | WIT-scaled restore with base floor and base+20/100 cap; WIT-scaling scope (1016/1254 vs scrolls/pet); death restoration credit/total/applied caps; Mass Resurrection corpse-ally eligibility (dead, clan/alliance, radius, self excluded); pet revive restore; pending-entitlement single-use restore/clear | `resurrectRestorePct_bounds`, `resurrectRestorePct_between`, `resurrectRestorePct_le_base_add_twenty`, `resurrectRestorePct_mono_wit`, `skillRecoveryPct_1016`, `skillRecoveryPct_1254`, `skillRecoveryPct_raw_scrolls`, `deathRestoreCredit_le_expLost`, `deathRestoredExp_full_percent`, `deathRestoredExp_40_percent`, `deathRestoredExp_half_tie`, `massResurrectEligible_of_same_clan`, `massResurrectEligible_out_of_range`, `massResurrectEligible_self_excluded`, `petReviveRestoredExp_le_lost`, `petReviveRestoredExp_half_tie`, `entitlementRestore_once`, `entitlementRestore_after_clear` |
| `C4Spec/Quest.lean` | quest rate composition, EXP/SP scaling with round-half-up, Adena rate fallback and floor scaling | `questRewardExp_of_integer_rates`, `questRewardSp_of_integer_rate`, `questAdenaEffectiveRate_override/fallback`, `questAdenaReward_of_integer_rate`, `questAdenaReward_bounds_of_nonneg_rate`, `floorClamped_spec_of_nonneg` |
| `C4Spec/Karma.lean` | karma constants, PK-kill karma formula (max(1)-normalized levels), EXP-driven wash/lost cap | `pkKillKarma_le_max/ge_min`, `pkKillKarma_eq_min_of_low_pk`, `pkKillKarma_known_values` (incl. level-0 normalization), `karmaWashForExperience_spec/mono`, `karmaLostForExperience_le_held/le_wash`, `karmaLostForExperience_eq_held_of_wash_ge` |
| `C4Spec/Pvp.lean` | PvP flag predicate, kill-outcome matrix, PvP/PK/karma tally transitions | `flagsAttacker_true_iff`, `killOutcome_flagged_white_pair`, `killOutcome_mutual_war`, `killOutcome_karma_victim`, `killOutcome_summon_white_unflagged`, `killOutcome_not_player`, `tallyAfterKill_pk/pvp/karma`, `tallyAfterKill_karma_reads_before_pk`, `tallyAfterKill_karma_le_max` |
| `C4Spec/Drops.lean` | Deep Blue gap/penalty/`/3` multiplier/0.0001% floor/Adena normalization; spoil 4-decimal round-half-up, guaranteed/remainder split and yield bounds | `deepBlueRule_gap8_inactive`, `deepBlueRule_gap9`, `deepBlueRule_gap10`, `deepBlueRule_gap20_zero_multiplier`, `deepBlueRule_multi_attacker_eq`, `deepBluePenaltyPercent_mono`, `deepBlueChanceMultiplier_antitone`, `deepBlueRate_adena_preset_cancels`, `spoilChanceUnits_tie_rounds_up`, `spoilChanceUnits_below_tie_rounds_down`, `spoilGuaranteed_add_remainder`, `spoilYieldMin_le_max` |
| `C4Spec/Npc.lean` | Strong Type NPC max HP: `max(1, roundHalfUp(base * maxHpMul + maxHpAdd))` with C4 `maxHpAdd = 0`, half-point ties and min-1 clamp | `strongTypeMaxHp_eq`, `strongTypeMaxHp_natCast`, `strongTypeMaxHp_half`, `roundHalfUp_half_nat`, `roundHalfUpClamped_half_nat`, `strongTypeMaxHp_mono_base/mul`, `strongTypeMaxHp_min_clamp`, `strongTypeMaxHp_known_values` (794/798/3054x9/784/783/541/62/1/3) |
| `C4Spec/Trade.lean` | Player trade raw-row/weight give-away allowance, row-freed predicate and MAX_STACK stack merge cap | `slotsAllowed_eq`, `slotsAllowed_giveaway_over_limit`, `slotsAllowed_full_bag_new_row`, `remainingRowCount_full/partial`, `weightAllowed_giveaway_over_limit`, `weightAllowed_overweight_cannot_get_heavier`, `weightAllowed_neutral_equal`, `stackMergeAllowed_overflow`, `stackMergeAllowed_known_values` |
| `C4Spec/Economy.lean` | Castle shop tax/treasury: Seven Signs Strife ceilings, `taxQuote`/display/aggregate charge, quote existence/invalidation, Aden tribute and per-treasury `MAX_ADENA` caps | `taxLimitPct_known_values`, `taxQuote_known_values`, `display_price_rounding_discrepancy` (33x2: 74 vs 75), `taxQuote_le_price`, `purchaseCharge_ge_subtotal/ge_tax`, `creditTreasury_le_max`, `adenCreditFor_le_tribute`, `quoteMatches_self`, `quoteChanged_self`, `distributeTax_tribute_le_tax`, `distributeTax_totalCredit_le_tax`, `distributeTax_sellerTreasury_le_max`, `distributeTax_adenTreasury_le_max_some` |
| `C4Spec/Shots.lean` | Soulshot/spiritshot grade tables, compatibility/beginner shots, action selection, weapon cost, grade flags, load/charge state machine, melee miss discharge, cast clear, and shot P.Atk/M.Atk/heal/effect-land/cast-time multipliers | `shotIdFor_known_values`, `compatible_exact_grade`, `actionShotKind_known`, `soulshotAttackFlags_known`, `tryCharge_first_charge`, `tryCharge_consumed_le_owned`, `tryCharge_charged_implies_loaded`, `meleeSwing_miss_discharges`, `meleeSwing_hit_uses`, `clearForCast_magic/physical`, `meleePAtkMul_known`, `magicMAtkMul_known`, `healPowerMul_known`, `effectLandModifier_known`, `castTimeMul_known` |
| `C4Spec/Movement.lean` | `ValidatePosition` fall threshold/damage/HP floor, immobile 16 XY / 64 Z tolerance and underground-snap 100 tolerance components | `fallApplies_height_le`, `fallApplies_height_334`, `fallDamage_known_values`, `fallHpAfter_known_values`, `fallHpAfter_le_current`, `fallHpAfter_ge_one_of_positive`, `immobileStopNeeded_boundaries`, `undergroundSnapZ_known_values` |
| `C4Spec/Restart.lean` | karma gate, chaotic index `min(count-1, floor(roll*count))` range/known values, gatekeeper offset `(50, 0)` | `closesTowns_known`, `usesChaotic_karma_zero/one/240/negative`, `usesChaotic_no_points`, `chaoticIndex_lt_count`, `chaoticIndex_known_values`, `gatekeeperOffset_known`, `gatekeeperDestination_spec/known` |
| `C4Spec/Warehouse.lean` | personal warehouse capacity (race base 100/120 + 6 per Expand Storage 1371 level, max 148/168), inventory capacity (80/100 + 6 per 1372 level, max 128/148), clan warehouse 20+6*1371, private sell/buy 3/4+dwarf+1370, recipe 50+6*1368/1369, legacy `playerWarehouseSlots` override (1..1000), ExStorageMaxCount composition and deposit/withdraw admission | `warehouseCapacity_nonDwarf_zero` (100), `warehouseCapacity_dwarf_zero` (120), `warehouseCapacity_nonDwarf_max` (148), `warehouseCapacity_dwarf_max` (168), `warehouseCapacity_clamped_high`, `warehouseCapacity_negative_level`, `warehouseCapacity_bounds`, `warehouseCapacity_monotone`, `warehouseCapacityAt_step`, `effectiveWarehouseCapacity_none/some`, `legacyWarehouseSlotsValid_known`, `warehouseDepositFits_merge`, `warehouseDepositFits_new_row_iff`, `warehouseDepositFits_new_row_at_capacity`, `warehouseDepositFits_mono_capacity`, `inventoryWithdrawFits_new_row_at_capacity`, `inventoryCapacity_bounds`, `clanWarehouseLimit_bounds`, `exStorageMaxCount_human_default`, `exStorageMaxCount_dwarf_expanded`, `exStorageMaxCount_legacy_override` |
| `C4Spec/Inventory.lean` | slot row accounting, pickup slot/refusal, Weight Penalty integer thresholds/effects | `rowSlots_stackable`, `pickupRefusal_slots_before_weight`, `weightPenaltyGrade_known_values`, `weightPenaltyBlocks_known_values` |
| `C4Spec/Items.lean` | restricted item ids, strict vs permissive stackable defaults, row amount, pet-locked predicate, dropped-enchant reset | `isDropRestricted_iff`, `petLocked_iff`, `hotStackable_missing_false`, `coldStackable_missing_false`, `droppedEnchant_known_values` |
| `C4Spec/Enchant.lean` | D2 30-scroll catalog, target/category/grade validity, max 32767, chance 66/40/52/54, safe thresholds, crystal count/break yield/ids; D3 enchant step/per-grade scaling, i32 saturation and monotonicity | `enchantScrollCatalog_size`, `validTarget_rejects_fishing_rod`, `chanceFor_safe_is_100`, `isSafeEnchant_full_body_armor`, `crystalCount_known_values`, `breakCrystalYield_known_values`, `enchantSteps_known_values`, `weaponEnchantPatkBonus_le_max`, `armorEnchantDefBonus_mono_level` |
| `C4Spec/Requirements.lean` | seven-flag gear requirement bitmask, condition flags, weapon masks and shield bit | `weaponMask_known_values`, `computeWeaponMask_shield_bit`, `bitmask_known_values`, `condition_combined_known_values` |
| `C4Spec/Craft.lean` | auto common craft level, automatic skills, craft-level fallback, learning/consumption, product/slot/weight limits, success/consume-on-failure, station batch/price/scroll strip | `autoCommonCraftLevel_known_values`, `autoCommonCraftLevel_le_nine`, `useRecipeItem_known_values`, `craftOutcome_failure_consumes`, `craftCapacityFits_known_values`, `craftLoadFits_over_max`, `stationBatchPrice_known_values`, `stripRecipeScroll_known_values` |
| `C4Spec/Store.lean` | private sell/buy limits (max 12/13), title/row/price checks, restricted-template table, buy settlement item/Adena conservation and seller cap | `storeSellLimit_le_twelve`, `storeBuyLimit_le_thirteen`, `isRestrictedStoreItem_known_values`, `settleStoreBuy_item_conserved`, `settleStoreBuy_adena_conserved`, `settleStoreBuy_seller_cap` |
| `C4Spec/WorldRules.lean` | D4 geodata codec/step/index/clearance/heuristic, zone Z/underground/water/AABB/siege-side, aggro range/Z/silent/festival/grace/guard, spawn period/corpse/Orfen/Grand Boss/seal, restart availability/priority/flags/escape, NPC AI chance/AI-type/reuse/loop/wander/control | `decodeCellZ_bounds`, `decodeCellZ_known_neg8/min/max`, `cellStepAllowed_closed_destination/steep_up_rejected/up_64`, `verticalHeuristic_symmetric`, `zoneContainsZ_underground_unknown_z/outside_z/inside`, `waterContains_npoly_upper_edge_excluded/cuboid_upper_edge_included`, `siegeSide_owner_defender/attacker_reg/nonparticipant_none`, `aggroRangePass_*`, `aggroEngages_*`, `spawnGrace_9999/10000`, `townGuard_*`, `periodActive_*`, `corpseDecay_known`, `orfenBucket_known`, `grandBossDelay_known/hour_bounds`, `restartAvailable_*`, `restartPriority_*`, `dieRestartFlags_*`, `escapeRecallAllowed_*`, `skillChancePct_known`, `aiTypeFor_*`, `awayFromHome*_boundary`, `impairmentSuspendsLoop_known` |
| `C4Spec/PvpParty.lean` | D5 PvP flag phase/mark/trigger/credit/relation/suppression, karma thresholds/total cap/overflow/guard/access/town travel, Giran Arena bounds/duel transitions/interaction/buff eligibility, party invite/leave/promote/oust/dismiss/change-leader/distribution/non-hostility/reward scope/loot, command-channel activation/limits/leader/non-hostility | `l2soloFlagMs_eq`, `c4FlagDurations_eq`, `flagMark_active_iff`, `l2soloFlag_active_at_mark/inactive_at_expiry/renew_extends`, `c4Flag_blink_last_5s`, `flagTrigger_*`, `creditKill_*`, `autoAttackable_*`, `relationBits_match_lisvus`, `zoneSuppression_*`, `chaotic_iff`, `pkDropEligible_boundaries`, `karmaAfterAward_total_can_exceed_max/overflow_saturates/ge_karma/le_i32max`, `guardEngages_*`, `gatekeeperRefuses_iff`, `altKarma_defaults`, `closesTowns_iff`, `duel_*`, `selectDuel_single_active`, `arenaCanInteract_*`, `arenaSuppress_implies_different`, `automaticArenaBuff_*`, `canInvite_*`, `leaveDisbands_boundary`, `leaderPromotes_boundary`, `oustDisbands_boundary`, `changeLeaderAllowed_leader_only`, `distributionClamp_known`, `nonHostility_*`, `rewardMembers_ignores_cc`, `rewardEligible_boundary`, `partyRewardRadius_eq`, `partyQuestMaxHeightDiff_eq`, `lootRecipient_*`, `channelActive_boundary`, `canAddPartyToChannel_full_false`, `channelDisbands_boundary`, `channelLeaderFollowsParty_known` |

`crates/l2-c4-refinement-lean` imports `C4Spec` and the generated `l2-progression-lean`, `l2-c4-rules-lean`, `l2-economy-lean`, `l2-geodata-lean` and other extracted models and proves 105 audits across 15 modules in Goal v14 (105 audits / 15 modules: Economy, Enchant, Geodata, Progression, ShopPrice, Siege, Warehouse, WeightPenalty, Servitor, HardCaps, Combat, EnchantScaling, Requirements, Reflection, Vitals; referenceProofDebt 0; Goal v14 adds Reflection.lean, Vitals.lean and Geodata LOS theorems), extending the Goal v12 snapshot of 19 bridged rules (17 proven, 2 partial) and 9 classified refined. Both partial rules (`enchant.chance_and_safe`, `siege.castle_services_and_recovery`) remain partial refinement (post-runtime formal proof debt); Goal v12 adds `Servitor.lean` (`servitor.exp_penalty`) and `HardCaps.lean` (`stats.hard_caps`); `weight.penalty_grade_and_effects` is proven/full in `C4Spec.Stats` with `refinementStatus: none`, while frozen-parity `C4Refinement.WeightPenalty` theorems remain attached to `inventory.weight_limit_and_penalty`. The pre-v2.1 death-penalty refinement module (2 theorems) was retired in the v2.1 model update when the 10/7/4 bracket model was replaced by the v2.1 taper; frozen `l2-c4-rules-lean`/`l2-c4-rules-verified` death kernels remain only for frozen-runtime parity and the canonical v2.1 death model is proven in `C4Spec/Proofs/DeathPenalty.lean`. Both partial rules (`enchant.chance_and_safe`, `siege.castle_services_and_recovery`) remain explicit ceilings (unextracted runtime code/kernels; not upgradable by pure Lean without fake refinement); weight refinement is none (canonical weight is clean-room `C4Spec.Stats`; frozen-parity `C4Refinement.WeightPenalty` remains only on `inventory.weight_limit_and_penalty`); death v2.1 and party Aeneas refinement are intentionally retired/deferred to Goal v15 one-pass clean-core runtime (do not bridge frozen legacy kernels). Reward/party/quest/resurrection runtime code is f64/pipeline logic with no generated Aeneas model and stays tested-only. Karma/Pvp clean-room
proofs cover the integer formulas and outcome/tally matrix, but their Rust runtime counters/callers
have no Aeneas model and their registry rules also stay `tested-only`. C4Spec/Drops clean-room
proofs cover the deterministic rational/integer Deep Blue and spoil rounding rules; the runtime
f64 rates, level arithmetic and RNG draws have no Aeneas model and stay `tested-only`.
C4Spec/Npc clean-room proofs cover the exact rational/integer Strong Type max HP scaling and
round-half-up/min-1 model; the runtime f64 base/multiplier product, `f32` hot snapshot and JSON
skill lookup have no Aeneas model and stay `tested-only`.
C4Spec/Trade clean-room proofs cover the exact integer/rational raw-row allowance, row-freed
predicate, weight allowance and MAX_STACK merge cap; the runtime f64 load sum, SQLite slot-limit
reads and delivery-target SQL selection have no Aeneas model and stay `tested-only`. The D3a combat crit/modifier rules (`hit.night`, `crit.physical`, `crit.physical_skill`, `crit.magic` and the crit subset of `stats.effect_stat_keys`) are f64/RNG tested-only and add no C4Spec theorems; the clean-room audit count at the theorem-audit governance pass was **1,560** combined after the 30 C4Spec/Shots theorems, 30 C4Spec/Movement+Restart component theorems, 47 C4Spec/Warehouse theorems, 122 D2 coverage theorems (Inventory 21, Items 14, Enchant 28, Craft 19, Store 14, Trade +12, Economy +14), 362 D6/D7 coverage theorems (Clan, SevenSigns, Siege, Manor, QuestRuntime), 238 D1+D8 coverage theorems (LevelUp 17, Eligibility 29, ExpMul 15, Sp 24, Rounding 23, Rng 29, QuestState 50, Pet 51) and 231 D4/D5 coverage theorems (WorldRules 109, PvpParty 122), i.e. 450 at D3a + 30 + 30 + 47 + 122 + 362 + 238 + 109 + 122 + 44 D3 coverage (Requirements 26, D3 Enchant scaling 18).
C4Spec/Economy clean-room proofs cover the exact integer castle tax quote, per-item display vs
aggregate charge, quote invalidation, Aden tribute and per-treasury cap model; the Rust pure
helpers have no Aeneas refinement, and the SQLite transaction, wall-clock minute buckets and
observer projection stay `tested-only`. C4Spec/Shots clean-room proofs cover the exact
integer/rational shot catalog, compatibility, action selection, weapon cost, grade flag,
load/charge/discharge state machine and multipliers; the runtime f64 formula evaluation, JSON item
template/per-action lookup, SQLite item consumption and packet ordering have no Aeneas model and
stay `tested-only`.
C4Spec/Movement and C4Spec/Restart clean-room proofs cover the D4 fall formula/HP floor/tolerance and restart karma/index/gatekeeper components; the runtime f64 hypot/stat arithmetic, RNG stream, data tables, geodata/water state and SystemMessage wiring have no Aeneas model and stay `tested-only` (the fall, restart-destination and ValidatePosition tables are oracle-tested and cross-checked against the real pre-cutover JS modules).
C4Spec/Warehouse clean-room proofs cover the exact integer personal warehouse capacity,
Expand Storage/Inventory clamps, ExStorageMaxCount composition and deposit/withdraw admission
model; the runtime INI parser, `i32` skill reads and SQLite row counts have no Aeneas model and
stay `tested-only` (the pure `l2-server/src/warehouse_limits.rs` helpers mirror the proved model).

C4Spec/Requirements and the D3 C4Spec/Enchant scaling extension prove the seven-flag requirement bitmask, condition truth table, weapon masks/shield bit and enchant step/per-grade saturation/monotonicity models (26 + 18 theorems); the runtime bitmask/condition helpers and enchant f64/classification paths have no Aeneas refinement and remain tested-only, with `req.bitmask_evaluator` and `enchant.stat_scaling` classified `modeled-invariant` (clean-room model properties proven; no Aeneas refinement or Rust consumer; runtime frozen). Goal v11 model-sync updates the Combat shield/magic models and proofs (Combat +4 audits; renamed definitions/theorems) and the Manor accounting/settlement/config-window models (27 new audits); these remain clean-room reference proofs with no Aeneas refinement, and frozen runtime/adapter behavior is tracked as runtime lag.

### 8.2 Tested only / oracle vectors

#### Historical snapshot (through the Goal v11 model-sync freeze)

> Counts/classifications in §8.2–§8.4 describe the M5/Goal v11 state; Goal v14 current truth is §8.10.

**Historical M5 snapshot (`ec1b426e3`, pre-v2.1):** 4,866 C4Spec audits, 62 refinement audits, 102 oracle-vector files / 7,207 vectors, 434 citations, 401 divergences across 220 rules and 17 decisions, 14 table schemas / 5 linked audits; catalog 298/298 proposed IDs and 377 rows / 316 rules. **Historical reference-arbitration snapshot (2026-12-17):** 524 citations, 403 divergences across 220 rules and 29 decisions; oracle-vector files remained 102 / 7,207 at that snapshot. **Historical state (Goal v11 model-sync freeze; Goal v9 baseline + Goal v10 runtime-target freeze):** Goal v10 adds the runtime target matrix (316/316 rules labelled, A1–A11, sign-off 3/3; §8.6) and Goal v11 resolves MSD-01..MSD-03 and syncs C4Spec/Combat, C4Spec/Manor, proofs and oracle vectors to that target (`modelSyncDebt` 0; `readyForRuntime` true; §8.7); 5,008 C4Spec audits (Combat +4, Manor +27; 4,977 at Goal v9), 4,699 rule theorem claims, 62 refinement audits across 8 modules (17 bridged rules: 15 proven, 2 partial; 9 rules classified refined), 102 files / 7,343 vectors, 531 citations, 411 divergences / 221 rules / 29 decisions, 14 table schemas / 5 audits; conformance status pass 117 / fail 17 / unsupported 76 / not-executed 106; adapter 4,296 handled / 3,416 supported = 3,314 pass / 102 fail / 880 unsupported; existing-oracle 549 executed (7.48%; 626 file-level); union 3,911..3,911 / 7,343 (53.26%); mismatch 17 documented-divergence rules / 102 vectors with 0 new-finding; crosswalk 19 entries / 12 explained runtime-lag / 2 unsupported / 0 unapplied; blocking 79 PASS (magic.resist_outcome demoted with justification); classes vector-executable 183 / known-divergence 42 / uncovered 30 / runtime-path 31 / data-only 17 / model-only 13; classification 162 tested-only / 51 modeled-invariant / 45 open-gap / 25 data-verified / 24 proven / 9 refined; leanStatus proven 137 / math-model 89 / proven-component 62 / data-invariant 28; refinementStatus none 299 / proven 15 / partial 2; see §8.5 and the closure table below for current module/depth/P2 numbers. Both partial rules and the weight refinement split are explicit ceilings; death v2.1 and party Aeneas refinement are intentionally deferred to Goal v14 clean-core runtime. Pass-specific counts below are retained as dated snapshots.

`verification/c4/rule-registry.json` has 316 rules (current classification: 162 `tested-only`, 24 `proven`, 9 `refined`, 51 `modeled-invariant`, 25 `data-verified` rules and 45 `open-gap` rules; the data-verified rules include `npc.grand_boss_overlay`, `item.stackable_semantics`, `item.data_bounds`, `pvp.config_defaults`, the D6/D7 content audits and the D8 table-schema/divergence controls). D2 has 40 registered rules covering all D2 discovery areas A-I, including two new D2 areas (Enchant and crystal rules, Private stores and settlement); its 46 rows are 29 `tested-only`, 6 `refined`, 9 `open-gap` (3 open-gap rules plus 6 residual planned rows) and 2 `data-verified`. The stacked D6/D7 coverage pass adds 87 rules (54 D6, 33 new D7 plus existing `npc.grand_boss_overlay`) and 90 rows (54 D6 rules, 33 new D7 rules, 3 out-of-scope), bringing combined totals to 178 rules and 241 rows (D6 54/62, D7 34/39) before the D1+D8 pass; the D1+D8 coverage-completion and review-fix pass adds 21 rules (18 new D1 rules, bringing D1 to 51; 3 D8 rules) and 17 rows (D1 57 rows = 51 rules + 6 residual rows; D8 12 rows), bringing the combined totals to 199 rules and 258 rows at that point (D1 51/57, D2 40/46, D3 11/22, D4 6/14, D5 0/6, D6 54/62, D7 34/39, D8 3/12). The D4/D5 coverage pass adds 57 in-scope rules (37 D4, 20 D5) and 2 out-of-scope rows, bringing the D4/D5 combined totals to 256 rules and 317 rows (D1 51/57, D2 40/46, D3 11/22, D4 43/53, D5 20/26, D6 54/62, D7 34/39, D8 3/12); the D3 coverage pass adds 60 rules and 11 refreshed area rows, bringing the combined totals to 316 rules and 377 rows (D1 51/57, D2 40/46, D3 71/82 = 49 tested-only, 2 proven, 2 modeled-invariant, 18 open-gap rules plus 11 area rows, D4 43/53, D5 20/26, D6 54/62, D7 34/39, D8 3/12); `geodata.virtual_obstacles` and `prototype.bot_planner_wish_boundary` are the two D4 out-of-scope rows added (D4 has 7 area rows and 3 out-of-scope rows). The `open-gap` rules `item.data_reference_integrity` and `craft.recipe_data` pin the D2 data-invariant baseline under issue 318 and `craft.manufacture_station` records the native manufacture-shop feature gap under issue 339; `npc.grand_boss_overlay` records the D7 Grand Boss overlay audit under issue 328; the D2-1 `shop.castle_tax` rule and the D2-4 `warehouse.capacity` rule are `tested-only` with proven C4Spec/Economy and C4Spec/Warehouse clean-room models. The `proven`/`refined` rules are
the `l2-c4-rules-verified` death EXP-loss bracket/quartering functions (full) and the servitor EXP penalty value-set/bound (component; exact skill-id mapping vector/data-audited), `progression.max_level` / `progression.exp_cap_award` / `progression.level_resolution`
proven via `C4Spec/Progression` + `ProgressionLean` + `C4Refinement`, the D2a
`adena.wire_cap` / `stack.split_merge_cap` / `warehouse.deposit_fee` /
`warehouse.deposit_withdraw_conservation` rules proven via `l2-economy-lean`, and
`shop.sell_price_and_guards` proven at component scope (`provenScope: component`) via `C4Lean.Proofs.npc_buy_price_spec`, and `enchant.outcome_and_break` proven/refined via `EconomyLean.Proofs.apply_enchant_spec` plus the refinement bridge for the no-overflow/safe-success/blessed-no-break/break-to-zero branches while the reject condition, exact non-safe/non-blessed break mapping, runtime guards/RNG/SQL are vector/test-pinned and partial under issues 347/321).
`death.penalty_context_derivation` and `death.karma_item_drop` are the M2-2 tested-only rules pinned by
`death-context-derivation.json` (35 vectors) and `pk-item-drop.json` (52 vectors), cross-checked
against pre-cutover `Die.js`/`PkDropPolicy.js` and consumed by `c4_death_oracle_vectors.rs`. `trade.capacity_guards` is the D2-5 tested-only rule pinned by `trade-capacity.json` (30 vectors), with C4Spec/Trade proofs and cross-checks against real `BotTradeService.inventoryCapacity`.
`shop.castle_tax` is pinned by `shop-tax.json` (50 vectors) cross-checked against pre-cutover
`CastleFinance.js`, `CastleServices.js` shopTaxes, `SevenSigns/Rules.js` and `NpcSellRules.js`,
with C4Spec/Economy clean-room proofs (43 theorems; 1,554 total combined C4Spec audits at the D3 pass = 450 stacked + 30 C4Spec/Shots + 30 C4Spec/Movement+Restart + 47 C4Spec/Warehouse + 122 D2 coverage (Inventory 21, Items 14, Enchant 28, Craft 19, Store 14, Trade +12, Economy +14) + 362 D6/D7 coverage + 238 D1+D8 coverage + 109 C4Spec/WorldRules + 122 C4Spec/PvpParty D4/D5 coverage + 44 D3 coverage (Requirements 26, D3 Enchant scaling 18); 1,560 after the theorem-audit governance pass adds 5 formerly private helper lemmas and 1 C4Spec/Rounding model theorem).
The D3a combat crit/modifier slice adds the tested-only rules `hit.night`, `crit.physical`,
`crit.physical_skill`, `crit.magic` and `stats.effect_stat_keys` (crit modifier subset), pinned by
`hit-crit.json` (84 vectors) and cross-checked against real `Formulas`/`HitRules`/`C4WeaponSA`. The D3a target/PvP damage-modifier slice extends `stats.effect_stat_keys` with the target/PvP/race/undead/vulnerability/resist subset and adds `damage.target_modifiers` and `pvp.damage_multiplier`, pinned by `damage-modifiers.json` (78 vectors: 3 stat-key, 55 target = 42 matrix + 11 real-NPC examples + 2 loaded-NPC audits, and 20 PvP = 19 formula/id + 1 source audit) and cross-checked against real `HitRules.targetModifier` and `C4WeaponSA.pvpMultiplier`; loaded-NPC audits cover 3,808 templates (3,750 base after the Grand Boss overlay + 32 synthetic gatekeeper + 26 Seven Signs), 2,362 race rows, 796 race-mapped, 365 undead under NpcTraits.isUndead and 960 passive-modified templates including grand-boss overlay/skillRows examples 12001/12169/12054/12055. The D3b slice adds `shot.item_grade_compatibility`, `shot.loading_consumption` and `shot.damage_heal_multipliers` as `tested-only` with proven `C4Spec/Shots.lean` models (30 theorems), 134 shot vectors and the 862-weapon per-action cost audit.
`verification/c4/oracle-vectors/` contains 102 files / 7385 vectors (Goal v11 model-sync added 42 vectors to existing files: hit.shield_block 46, magic.resist_outcome 14, damage.physical_skill_resolution 9, damage.magic_formula 16, damage.rounding_and_minimum 13, manor.order_and_trade 38, manor.sow_chance 11; 14 D4/D5 files / 856 vectors added by the D4/D5 coverage pass; 11 D3 files adding 1,867 vectors plus 19 vectors appended to `shots.json`, 1,886 added by the D3 coverage pass; coverage hardening adds 9 vectors in existing files) with provenance from public C4
references and the pre-cutover JS reference; expected values are never computed by Rust. `gen-oracle-vectors.mjs --check` verifies semantic drift (1e-9 relative tolerance
for f64 fields) and committed hashes; `check-citations.py --check` validates citation closure,
vector hashes and forbidden-token hygiene. `verification/c4/coverage-matrix.json` (and generated
`coverage-matrix.md`) maps all 377 rows — 316 registry rules (162 tested-only, 24 proven, 9 refined, 51 modeled-invariant, 25 data-verified and 45 open-gap rules), 46 residual/planned open-gap areas (91 open-gap rows = 45 open-gap rules + 46 residual rows), 28 data-verified rows (25 data-verified rules plus the authority-divergence, citation-hygiene and coverage-metrics controls), 51 modeled-invariant rows and 12 out-of-scope boundaries (the 10 D1+D8/D2/D6/D7 boundaries plus `geodata.virtual_obstacles` and `prototype.bot_planner_wish_boundary`) — across D1–D8; `check-coverage.py --check`
enforces 0 unmapped rows, registry/citation/vector/Lean closure, per-rule vector membership and
status consistency, requirements-catalog closure (298/298 proposed IDs: 284 exact + 12 alias + 2 out-of-scope; merge headings 2/2; extras 20; D8 requirements 8/8; OOS boundaries 12/12; rules 316/316 accounted) and hardening-convention validation (`provenScope`, `nativeRef`, `relatedIssues`, `relatedRules`, `plan`, `dataEvidence`, decision register), printing the `Coverage catalog: ...` metric line; `coverage-requirements.json`/`coverage-requirements.md` hold the discovery-closure catalog and policy; `node verification/c4/gen-crosscutting-catalog.mjs --check` validates the D8 `reference-divergences.json` (417 divergences across 224 rules, 29 decision entries) and `table-schema-inventory.json` (14 hash-anchored tables, 5 linked audits). `node verification/c4/data-audit/check_item_inventory_integrity.mjs --check`
gates the read-only D2 data baseline (195-file SHA-256 manifest, including the loader source and all read `data/Npcs` files, 16 audit vectors): 6,089 item rows
-> 6,084 unique ids + 3 grand-boss items, 5 duplicate selfIds, 3,763/651/1,670 (+3) explicit
true/false/missing stackable flags, 0 bad prices/masses, 782 recipe rows with 133 recipes / 179
distinct missing ids in 634 references, 3,368 reward rows / 8,178 groups (11 overall > 100),
87 shop lists / 100 NPCs / 3,832 entries with 0 missing templates and 0 bad base prices. G-07 preset xN and `L2NODE_PROGRESSION_RATE` env override, blank-quest-rate INI
semantics, over-cap policy, the raw stage-gives Adena exception, the D2-2 attacker-level fix, the
scatter geodata landing simplification (R-D2-1), the 0.0001%-per-million Deep Blue floor
equivalence, overall > 100 yield semantics, the D2-4 warehouse capacity policy decision (C4 race/Expand Storage default with optional legacy 1..=1000 `playerWarehouseSlots` override; pre-cutover JS player default 300 recorded as a divergence), the D2-5
trade delivery-target/enchant stack-key divergence (recorded JS output in `referenceDivergence`) and the D2-12 bot-vs-player trade policy decision are recorded in
`rule-registry.json` `knownDivergences` / vector annotations. The M2-3 resurrection batch records the pre-cutover JS base-floor divergence for WIT below 20, the DB credited-vs-applied restoration delta when `expBeforeDeath` caps, and the Lisvus vs pre-cutover pet revive `_expBeforeDeath`/`lostExp` difference in `resurrect.*` `knownDivergences` and vector annotations. The D2-1 castle tax rule records the Lisvus-vs-JS Aden tribute/display-tax divergence, STARTING_TAX default, merchant-proximity/transactionBusy differences, malformed-packet ordering, C4Spec Nat-domain edges and malformed-state reset in `shop.castle_tax` `knownDivergences`/`gapNotes`.

The M2-3 resurrection slice adds five `tested-only` rules (`resurrect.skill_recovery`, `resurrect.mass`, `resurrect.pet`, `resurrect.death_restoration`, `resurrect.entitlement_lifecycle`) with 49 new C4Spec/Resurrect theorems, 990 base-power/WIT vectors, 52 mass/pet vectors and 26 restoration/lifecycle vectors; `resurrect-restore.json` was extended from 693 to 990 vectors. Runtime 1016/scroll single-target resurrection, scroll reagent consumption, restoration rounding/caps and the pending-entitlement lifecycle are tested; mass 1254 and pet 2179 remain explicitly rejected (issue 295).

The D2-4 warehouse slice adds one `tested-only` rule (`warehouse.capacity`) with 47 new C4Spec/Warehouse theorems, 48 vectors in `warehouse-capacity.json` (capacity samples, legacy override, pre-cutover default-300 divergence, ExStorageMaxCount 7-field matrix, deposit/withdraw admission boundaries), pure `l2-server/src/warehouse_limits.rs` helpers used by the deposit, withdrawal, ExStorage and inventory-limit runtime paths, and config/default-INI reconciliation for `playerWarehouseSlots` (blank default = C4 formula; explicit 1..=1000 legacy override; invalid values rejected at startup). The deposit/withdraw admission helpers `warehouse_deposit_fits`/`inventory_withdraw_fits` distinguish zero-new-slot merges (always admitted, including legacy over-capacity rows) from new rows (`occupied + newSlots <= capacity`).
**D2 coverage completion (`feat/c4-cov-d2`, historical D2 pass; at that pass 6 D2 rules were `proven`, while the final M5 classification has those 6 `refined`).** All 40 D2 discovery rules are registered across areas A-I: 40 D2 rules (29 `tested-only`, 6 `proven`, 3 `open-gap`, 2 `data-verified`) and 46 D2 rows (29 `tested-only`, 6 `proven`, 9 `open-gap` = 3 open-gap rules + 6 residual planned rows, 2 `data-verified`), adding `C4Spec/Items.lean`, `C4Spec/Inventory.lean`, `C4Spec/Enchant.lean`, `C4Spec/Craft.lean` and `C4Spec/Store.lean` plus Trade escrow/settlement and Economy shop-price/buy-guard extensions (122 new audited theorems; 679 total C4Spec audits). Nine new vector files (`inventory-rules.json` 35, `item-rules.json` 73, `shop-rules.json` 35, `warehouse-eligibility.json` 30, `trade-settlement.json` 45, `craft.json` 74, `enchant-rules.json` 179, `store.json` 145, `drop-instances.json` 15) add 631 vectors (48 files / 3,287 vectors) and are cross-checked against real pre-cutover JS for pickup refusal, item stackable/pet-locked predicates, warehouse deposit eligibility, NPC shop price scale, enchant catalog/category/grade/chance, common craft level, material plan, station strip and private-store limits. Public issues 337 (pet metadata/guards), 338 (pickup conservation), 339 (economy feature gaps), 340 (proven-helper wiring) and 347 (enchant state guards) are linked with existing 317-322 and 336; the canonical item/shop numeric audit is issue 359 (D2-11) and player-trade policy deltas issue 360 (D2-12). The discovery rule ID represented as the two-part alias ["item.drop_restrictions_and_pet", "data"] was normalized to `item.drop_restrictions_and_pet_metadata` (the contiguous token is a forbidden private-filename scan pattern); the crosswalk is recorded in the registry/matrix and gap report. No runtime code, data, live server or save changed. The stacked D6/D7 coverage pass adds 87 rules and 90 rows (54 D6, 33 new D7 plus existing `npc.grand_boss_overlay`, plus 3 out-of-scope boundaries), 13 vector files and 692 vectors, and 362 component theorems, bringing combined totals to 178 rules / 241 rows, 61 vector files / 3,979 vectors and 1,041 theorem audits.

The D6/D7 coverage pass adds `C4Spec/Clan.lean`, `C4Spec/SevenSigns.lean`, `C4Spec/Siege.lean`, `C4Spec/Manor.lean` and `C4Spec/QuestRuntime.lean` with 362 audited component theorems: member limits/name rules/privilege mask/level-cost table and war declaration/relation/quartering predicates (Clan), stone values/contribution limits/team split/owner thresholds/join/claim/cash/access/Strife/festival/pause rules (SevenSigns), siege side/registration/relation bits/capture/HQ/service/restart/clan-hall bid/rent invariants (Siege), sow/harvest chances/Strong Type yield/diamond conservation/rod immunity (Manor) and quest start/talk/journal/drop clamp/outcome/reward choice/cashout/abort/spawn ownership (QuestRuntime). These are clean-room component models with no Aeneas refinement; runtime state, f64/RNG and data-driven tables remain `tested-only`/`modeled-invariant`/`data-verified` as recorded in the registry, and runtime gaps stay open with issues 325-351.

**D3 coverage pass (`feat/c4-cov-d3`, model/verification only, stacked on the D4/D5 coverage head `3513a83b7`).** Registers all D3a/D3b proposed rules: 60 new rule rows and 11 refreshed area roll-ups bring D3 to 71 registry rules (49 `tested-only`, 2 `proven`, 2 `modeled-invariant`, 18 `open-gap`) and 82 D3 rows; the combined matrix totals 377 rows / 316 registry rules and the combined vector set totals 102 files / 7,184 vectors (2,203 D3 vectors), 434 citations and 1,554 C4Spec theorem audits at the D3 pass (1,560 after the theorem-audit governance pass). It adds 11 oracle-vector files and 19 `shot.cost_modifiers` vectors (1,886 new vectors), `C4Spec/Requirements.lean` (26 theorems: seven-flag bitmask, condition flags, weapon masks/shield bit) and 18 D3 `C4Spec/Enchant.lean` stat-scaling theorems. `req.bitmask_evaluator` and `enchant.stat_scaling` are `modeled-invariant` (clean-room model properties proven, runtime path tested-only/open, no Aeneas refinement or Rust consumer); `stats.hard_caps` and `weight.penalty_grade_and_effects` are `proven`. Review fixes pin pre-cutover JS/native cleanse/cancel/negate/bane behavior (cleanse has no dispellable filter; JS `applyCancel` buff-only rate/maxCancelled; JS `applyNegate` type/power matching without maxCancelled), correct weight tables and native pDef/mDef guards, and record the C4/Lisvus-vs-JS divergence. Parked/unmerged heal, shield, effects, NPC-active-skill, pet/cubic and cast-break runtime work remains open/partial under issues 330/331/329/293/343/344/345/346/361; no runtime crate, data file or live save was changed.

**Coverage hardening pass (`feat/c4-cov-harden`, model/evidence/status only, stacked on develop `529780d66`).** Resolves the final completeness-audit evidence/traceability residuals without runtime changes: all 2,536 `jsRef.symbols` claims across 316 rules resolve in the listed pre-cutover reference paths at commit `b7df731ac2c00d773611f4e354ed4615398aa414` (0 absent; 46 audit-identified plus 3 further non-identifier claims corrected), with 27 rules carrying `nativeRef` (42 current-Rust mappings plus 3 conceptual entries with `rust: null`) for native-only/conceptual helpers; `provenScope` (`full` 5 / `component` 8 / `bounds` 1) qualifies every `proven` rule and row (proof-scope table in `verification/c4/README.md`); primary issues (#361/#322/#291/#362), concrete plans, five DEC-13..DEC-17 decision-register entries (17 total), `relatedIssues` (16 rules/19 rows), `relatedRules` (6 rules) and five `dataEvidence` additions close the traceability residuals; `geodata.astar_heuristic` is recorded `closed` as an implementation-invariant model. Targeted vectors extend `alliance.identity_and_relations` (1 -> 5) and `quest.abort_cleanup` (3 -> 8), adding 9 vectors for 102 files / 7,184 vectors. The reviewed delta adds the `l2solo-js-pledge-helpers` citation and ClanService/PledgeHelpers/response-index/ClanWarRules jsRef/provenance for the alliance display/refusal vectors (434 citations), adds the audited `clampLevel_idempotent`, `clampLevel_monotone_level` and `applyAward_current_le_max` claims to the progression rules, and pins the nonzero-counter fallback abort vector. New public issues #362 (corpse-decay failure accounting), #363 (R4 party radius/ownership) and #364 (R-D6-2/R-D6-3/R-D6-4 clan-war/alliance authority decisions) are linked; #191/#192 are structured `relatedIssues` links rather than primary issue links, and #302/#308 are prose-only parked bot tracks. Validation: vector/catalog/citation/coverage/data-audit `--check` all pass, `git diff --check` and leak scan clean; no Lean or runtime files changed.

**Coverage requirements catalog and convention enforcement (`feat/c4-cov-catalog`, stacked on the coverage-hardening head `fda293a10`).** `verification/c4/coverage-requirements.json` tracks discovery closure: 298 proposed IDs by source (D1 35, D2 40, D3a 35, D3b 35, D4 45, D5 20, D6 54, D7 34) mapping to 284 exact + 12 documented aliases + 2 out-of-scope rows, 2 D3b merge headings (3 D3a targets), 12 out-of-scope boundaries, 20 documented non-proposal extras (16 baseline D1 rules, `hit.night`, 3 D8 rules) and 8 D8 cross-cutting requirements. `check-coverage.py` enforces two-way catalog closure against the registry/matrix, validates the hardening conventions (`provenScope` on the 33 proven/refined rules/rows (full 30, component 3), `nativeRef` path/symbol mappings (42 rust + 3 conceptual entries; `.rs` under `crates/`, identifier match), `relatedIssues`/`relatedRules` closure (rule rows only), `plan`/traceability, `dataEvidence`, and the 17-entry `DEC-1`..`DEC-17` decision register with mandatory counts, and prints `Coverage catalog: 298/298 proposed IDs (284 exact + 12 alias + 2 out-of-scope); merge headings 2/2 (3 D3a targets); extras 20 (16 baseline-D1 + 1 baseline-D3 + 3 D8); D8 requirements 8/8; out-of-scope boundaries 12/12; registry rules 316/316 accounted`. The D8 citation-hygiene and coverage-metrics control rows document the catalog files and convention checks; `coverage-requirements.md` describes the mapping/alias policy and update workflow. Validation: vector/catalog/citation/coverage/data-audit `--check` suite (102 files / 7,184 vectors; 434 citations; 2,536 jsRef claims; 62 primary issues; 17 decisions; catalog 298/298) plus `git diff --check` and leak scan; no runtime or data file changed.

### 8.3 Resolved player-core discrepancies from the gap report

The D7 Grand Boss overlay slice adds one `data-verified` rule (`npc.grand_boss_overlay`) with 19 vectors in `npc-template-content.json` (102 files / 7,184 vectors total with the D2, D3a target/PvP, D3 full-coverage, D6/D7, D1+D8 and D4/D5 coverage slices), a public pinned Lisvus `npc.sql`/`npcskills.sql` reference extract (`data-audit/grand-boss-lisvus-reference.json`, 420/420 direct comparisons, 0 mismatches), and `data_loader.rs` overlay loading that replaces the 12 `npcs.json` placeholder rows (12001-12005, 12052, 12054, 12055, 12058, 12169, 12171, 12173) with overlay combat/vitals/clan/EXP/SP values before Strong Type scaling. Loader/combat/data tests pin all 12 rows, hot HP/flags and the 2,179,535/140,740 (12001) and 2,041,407/153,786 (12052/12169) kill rewards; the unported RaidBossBalance 0.75 policy (issue 335), active overlay skill execution/AI/flags and D4 minion/spawn/respawn sections remain recorded residual gaps (issue 328); overlay `traits.race`/`NpcTraits.isUndead` (12054/12055 undead) and passive `skillRows` are wired by the stacked D3a target/PvP slice. The D2 audit baseline hash was refreshed only for the changed `data_loader.rs` source (same census; 195 files).

- **Strong Type reward scaling**: hot solo and party kill rewards now multiply base EXP/SP by the
  permanent NPC Strong Type `maxHpMul` (loaded from `data/Npcs/Skills/*.json`, e.g. Blade Stakato
  794 = 2x -> 4206 EXP / 274 SP; Water Giant 798 = 5224 / 362; Gremlin 5198 stays 29 / 2).
- **Strong Type NPC combat max HP (#316, D3a)**: hot spawn/respawn, the live max-HP snapshot read
  by `StatusUpdate`/vitals consumers (`NpcInfo` carries no HP slot) and overhit `target_max_hp` now
  use `max(1, Math.round(baseMaxHp * maxHpMul + 0))` from the loaded permanent `maxHpMul` (794 1593
  -> 3186, 798 1870 -> 3740, 5165-5167 3054 -> 27486, 784 1279 -> 639.5 -> 640, 783 1220 -> 610,
  919 541 -> 270.5 -> 271, Gremlin 5198 62 control unchanged); cold bot spots scale max HP, the
  reward EXP coefficient (`tmpl.exp`, a level^2 coefficient) and SP by the same maxHpMul, while the
  pre-existing cold-bot level^2 approximation remains issue 302. C4Spec/Npc.lean proves the exact
  round-half-up/min-1 model and `npc-strong-type-hp.json` audits all 588 Strong Type NPC rows plus
  formula boundaries and the raw binding/skill-rule maxHpAdd scan. Strong Type reward scaling
  remains the PR #434 fix above.
- **Personal warehouse capacity and Expand Storage (D2-4, issue 319)**: personal warehouse capacity now follows the C4 race base 100/120 + 6 per Expand Storage (1371) level clamped to 0..8 (max 148/168), used for deposit admission and the ExStorageMaxCount warehouse field; deposit/withdraw admission uses pure `warehouse_deposit_fits`/`inventory_withdraw_fits` helpers (zero-new-slot merges always admitted, new rows require occupied + newSlots <= capacity), and withdrawal checks the receiver inventory capacity (80/100 + 6 per 1372 level, max 128/148) rather than warehouse capacity. `[GameServer] playerWarehouseSlots` defaults blank (C4 formula) and honors 1..=1000 as an explicit legacy override; invalid native values fail startup. C4Spec/Warehouse proves 47 theorems, `warehouse-capacity.json` adds 48 vectors, and runtime/config tests cover exact capacity, Expand Storage, merge/legacy-over-capacity admission, withdrawal and launcher validation. Native clan warehouse runtime remains a D2-9 residual gap.
- **Combat crit/modifier and night wiring (D3a, issues 330/293)**: hot physical skills and blows
  now roll physical-skill criticals (`BaseCritRate * 10 * STR_mod`; 345/346/347/348/361/362 carry
  BaseCritRate 15 in data) and double rounded damage on success; player/NPC/bot melee and physical
  skills read pCritDamageMul/Add from the full stat snapshot, Critical Anger 4681 adds +248 on
  non-perfect-block player normal melee and hot bot melee crits at HP > 12 (NPC melee passes no
  anger), hot skill and bot magic criticals read mCritRateMul/Add (Wild Magic 1303 x4 etc.) and the
  three hot position-context call sites pass `stat_sources::is_game_night_now()` so the -10% night
  hit penalty applies. `hit-crit.json` pins the formulas against real Formulas/HitRules/C4WeaponSA
  and audits crit sources, including base-vs-situational skill stats (355/357/1348/1357 pCritDamageMul
  only situational), 9 base pCritDamageMul skills, 16 weapon_sa.json pCritDamageAdd entries (2
  unconditional + 14 minEnchantLevel-4 conditional) and 13 equipment SA items; hot tests cover
  Vicious Stance 312, Ring of Baium 6658, SA Critical Damage, Critical Anger, Shock Blast 361 and
  Spoil Crush 348 (each crit + non-crit), Wild Magic + Wind Strike, a day/night hit flip and cached
  bot-view melee/magic/night paths. These rules are f64/RNG tested-only and add no C4Spec theorems;
  target/PvP/weapon/undead/race modifiers are wired by the stacked D3a target/PvP slice; shields,
  reflection/absorb, situational behind-target crit stats, Critical Anger HP drain/on-crit procs,
  flat mCritRate items and the wider stat-key domain remain open in the D3 open-gap rows under
  issues 330/293.
- **Target/PvP/race/undead damage modifiers (D3a, issues 330/293)**: hot player melee, player physical/magic skills and drains, blow and charge-spender paths, bot melee/magic and NPC melee now apply `Attack.hitModifier`/`HitRules.targetModifier` (target weapon/element weakness, attacker undead/race bonus) and `C4WeaponSA.pvpMultiplier` only for playable-vs-playable pairs (player/bot melee, physical skills/blows and magic; NPC attackers/targets stay 1.0, no blanket halving). `EffectStatModifiers::apply_stat` accumulates the 33 target/PvP/race/undead/vulnerability/resist keys (plus existing `reflectDam`, with armor-set/equipment/skill-rule key-domain census and 7-of-13 resist keys lacking a data source); `NpcTemplate` loads `race`, `NpcTraits.isUndead` (`undead` flag OR race `undead`; 365 templates = 348 flag + 17 race-only) and deduplicated bound passive vulnerabilities including the Grand Boss overlay and `c4_grand_bosses.json#skillRows` (960 templates from 25 passive bindings across 18 distinct skills; examples 409/956/1086/135/921/5198/12001/12169/12054/12055). `damage-modifiers.json` (78 vectors) pins the target matrix, 11 real-NPC examples (135 `pAtk-monsters` -> 0.75; 794 physical `pAtk-insects` -> 1.5), loaded-NPC audits and 20 PvP vectors; runtime tests pin undead 1.3x, race 1.5x, bow 0.5x, dagger 0.7x, fire 1.2x, grand-boss fire 1.5x/2.0x + holy 1.2x, and player/bot PvP 1.05x while player-vs-NPC stays 1.0. Shield/situational/reflection/effect-land, the unconsumed resist accumulator, cold expected-damage parity, NPC-melee runtime coverage, PvP defence/flags/relations and kill tallies remain with other slices (issues 330/293).
- **Hot soulshot/spiritshot load, consume and multipliers (D3b S1, issues 331/293)**: enabling a
  compatible auto shot now immediately charges the first weapon-cost shot (10 -> 8 at cost 2) with
  `ExAutoSoulShot` -> `ItemsList` -> load `StatusUpdate` -> 0x48 shot charge; manual `UseItem` on a
  shot loads one charge; melee/physical-skill/blow/magic casts reload the auto shot, apply the
  loaded flags to P.Atk/M.Atk/cast hit time/cooldown/effect land and clear at landing (including
  resisted/missed branches; a missed swing still discharges its loaded soulshot at swing end; a
  charge-spender landing rejected for missing charges keeps the loaded shot set like JS); attack
  packets carry `HITFLAG_USESS | grade`; disabling auto mode does not unload and relogin clears
  loaded/auto state while inventory counts persist. C4Spec/Shots.lean proves 30 models and
  `shots.json` has 153 vectors (134 for the three rules plus 19 `shot.cost_modifiers` vectors; catalog/compatibility/action selection cross-checked against real
  `ShotStock.js`, multipliers/cast time against real `Formulas.js`, weapon cost data scanned from
  all 862 weapon rows); integration tests cover first charge, manual use, hit vs miss, Power
  Strike, Mortal Blow, Sonic Blaster charge-spender damage/charge-failure, Wind Strike, resisted
  Poison, level-1 Poison effect-land distinguish, spiritshot cooldown 0.70 via direct magic
  semantic, and relogin. Remaining gaps: weapon SA Miser/Cheap Shot cost modifiers (B4, issue 331),
  hot heal x1.3/x1.5 execution (S2, issue 293) and pet/NPC/cold-bot shot supply (issue 293).
- **RestartPoint(0) regional/chaotic destination and revive state (D4, issues 323/295)**: `on_restart_point` no longer
  teleports to `default_spawn_for_class`; it now calls the pure `l2-world-data` `TownRespawn` rules
  (dungeon cell 21_25 below -3790 -> TI, respawn-zone polygons, 121-cell map, nearest-town
  fallback, Floran->Dion, gatekeeper offset (50, 0), karma > 0 chaotic PK point with one RNG draw)
  and sends the delay-0 `SocialAction 9` between `Revive` and `UserInfo`; runtime reuses the stacked
  M2-3 `l2_cold_world_core::resurrect::respawn_hp` helper while the D4 `restart::respawn_hp` helper
  is oracle-pinned for finite parity. `restart-destination.json` (243 vectors) audits every table
  and selection against real `TownRespawn.js` (the audit `regionGroups` is the resolved 121-cell map,
  not the raw `REGION_GROUPS` source lists; the native f32 snapshot is rounded by
  `restart_lookup_coord` before lookup with a unit-tested fractional-boundary caveat), and the live
  wire tests now assert the TI gatekeeper (-84058, 244604, -3728) instead of the starter spawn.
  Documented divergences: native UserInfo carries destination coordinates before `TeleportTo` while
  JS UserInfo is built at the death position (`TeleportTo` is authoritative), and `falling_until_ms`
  is not reset by restart (matching JS `actor.fallingUntil`).
- **ValidatePosition immobile/cooldown gate, fall and underground snap (D4, issue 324)**: the hot
  handler now ignores immobile reports (dead, Fake Death, rooted/disabled/immobile effects, seated,
  private store, player Weight Penalty Lv4) and only emits `StopMove` beyond 16 XY / 64 Z; the 10 s
  fall cooldown is honoured. Pure `movement` rules implement C4 fall damage (`height > 333`,
  `floor(max(0, height*maxHp/1000 + fallAdd)*fallMul)`, HP floor, SystemMessage 296, cooldown) and
  underground snap (canCheck guard, 100 tolerance, roof rejection, blocked admission);
  `movement-validate-fall.json` (53 vectors) is replayed through the real `ValidatePosition.js`
  `consume`/`isFalling`; non-finite fall stats are sanitized as documented and unit-tested for NaN vs
  +/-Infinity (NaN parity; +/-Infinity clamped/no positive damage; cooldown still set). Runtime
  fall/snap/barrier wiring remains open with issue 324 because the hot server has no player-path
  geodata/water model; the 512-unit mobile tolerance is kept as a documented native anti-cheat
  deviation.
- **Grand Boss overlay templates (D7, issue 328)**: `data_loader.rs` now applies `GrandBosses.npcs` after base/dynamic NPC loading and before Strong Type scaling, replacing the 12 placeholder rows. Queen Ant 12001 moves from 60,000 HP / 210.0483158 pAtk / exp coefficient 10 / 1,500 SP to 229,898 / 329 / 1362.209375 / 140,740; Core 12052 from 90,000 / 158.478296408802 / 10 / 1,800 to 162,561 / 535 / 816.5628 / 153,786; Orfen 12169 from 120,000 / 610 / 10 / 1,800 to 325,124 / 553 / 816.5628 / 153,786; all 12 rows also take overlay kind/name/hostile/raidBoss/base stats/speeds/collision/equipment/clan values. Zero Strong Type bindings target the 12 ids, so `maxHpMul` stays 1.0 and hot rewards are not double-scaled; the pre-cutover RaidBossBalance 0.75 weakened values are recorded but not applied (issue 335). Overlay `traits.race`/`NpcTraits.isUndead` (12054/12055 undead) and passive `skillRows` are wired by the stacked D3a target/PvP slice (12001/12169 bow+fire, 12054/12055 holy target modifiers); active overlay skill execution, AI/flags and D4 minion/spawn/respawn remain residual.
- **Resurrection batch (D1 M2-3)**: added `l2-cold-world-core::resurrect` (skill base-power/WIT scope, death restoration credit/total/applied caps, Mass Resurrection 1254 corpse-ally selection, pet 2179 revive restore, pending-entitlement lifecycle) and wired the restoration/respawn/clamp helpers into `persistence.rs`/`skills.rs`/`interaction.rs` plus scroll reagent consumption for 2014/2049/2062. Runtime tests cover scrolls 0/100/100, missing-scroll rejection, non-player corpse targets (dead NPC/summon, disconnected actors) rejected without reagent consumption, restoration rounding/extremes/caps, duplicate/relogin/restore-once and non-penalty clears; pet revive non-finite recovery clamps to 0 like PetRules; mass 1254 and pet 2179 remain explicitly rejected with issue 295 tracking.
- **Resurrection base floor**: `calc_resurrect_restore_pct` now floors the WIT-scaled result at the
  base power; Shillien Oracle (base WIT 19) restores 70% for power 70 instead of 66.5%.
- **Quest Adena scaling (G-09)**: `General.questAdenaRate` (fallback `questRewardRate`) is now
  parsed and the effective `preset * rate` is passed into declarative quest contexts, so authored
  `RewardDef` Adena is `floor(adena * rate)` (Q303 1000 -> 30000 at x10/rate 3; Q257 1100 -> 33000;
  x1/rate 1 -> 1000; `questAdenaRate=2.0` overrides to 20000). Raw `stage.gives` item-57 entries
  such as Q370 (3600) are granted verbatim and remain unscaled, matching pre-cutover JS/Lisvus.
  C4Spec/Quest Adena floor proofs, 14 quest-Adena vectors and the blank-rate native/JS divergence
  note are included.
- **Trade receiver capacity and give-away allowance (D2-5, issue 320)**: `settle_player_trade`
  now projects both receivers with raw inventory rows and the `max(current, limit)` allowance
  (overweight/over-capacity characters may give items away or swap equal weight, but cannot get
  heavier or grow rows), uses the delivery-target `(selfId, enchant, equipped = 0, no pet metadata)`
  stack projection, treats non-finite `maxLoad` as unlimited and finite `0` as a zero allowance, and
  applies slots -> weight -> stack error priority across both receivers. The pure helper lives in
  `crates/l2-items-core/src/trade_capacity.rs`; `trade-capacity.json` has 30 vectors (25
  cross-checked against real `BotTradeService.inventoryCapacity` and 5 delivery-target
  divergences recording the real JS output); `C4Spec/Trade.lean` adds 33 audited theorems (21 receiver capacity + 12 escrow/settlement). Five
  new settlement tests fail on the pre-fix receiver check and pass after the fix.
- **NPC castle shop tax/treasury (D2-1, issue 317)**: taxed NPC purchases now snapshot the castle
  territory quote, display per-item floor tax on the buy list, charge the base subtotal plus one
  aggregate floor tax, invalidate stale quotes on owner/tax/Strife-limit/range/talk changes, credit
  the selling castle and owned Aden with per-treasury `MAX_ADENA` caps, persist finance/tax income
  atomically with the Adena debit and delivery, load persisted tax/treasury at living-world init,
  and report raw residence tax, treasury and 24h credited income through the observer bridge.
  `C4Spec/Economy.lean` proves the integer model (43 theorems; 1,554 total combined C4Spec audits at the D3 pass = 450 stacked + 30 C4Spec/Shots + 30 C4Spec/Movement+Restart + 47 C4Spec/Warehouse + 122 D2 coverage + 362 D6/D7 coverage + 238 D1+D8 coverage + 109 C4Spec/WorldRules + 122 C4Spec/PvpParty + 44 D3 coverage; 1,560 after the theorem-audit governance pass) and
  `shop-tax.json` adds 50 vectors cross-checked against real `CastleFinance.js`,
  `CastleServices.js` shopTaxes, `SevenSigns/Rules.js` and `NpcSellRules.js`; NPC sales remain
  untaxed. Native setTax/treasury-spend UI and castle ownership persistence remain residual gaps.
- **Normal-drop Deep Blue attacker levels (D2-2, ordinary NPCs)**: `kill_rewards.rs::roll_reward_groups`
  now consumes the highest/last recorded attacker levels like JS `NpcRewards` -> `deepBlueRule`
  instead of only the last-hit killer level for ordinary NPCs; the multi-attacker regression test
  fails on pre-fix behaviour and passes with the fix, and the spoil positive-control test remains
  green. Spoil no-attacker fallback now stays inactive like JS instead of using the sweeper level
  (new deterministic test). Grand Boss NPCs 12001/12052/12169 use JS
  `GrandBossRuntime.dropContext` (main in-range damage contributor as `killerLevel`,
  `attackerLevels` filtered to <= `npcLevel + 8`), which native does not implement (issue 336;
  `drop.deep_blue` is `partial`), and JS `EffectTicker` DoT ticks record attacker levels while
  native DoT ticks do not (issue 293). C4Spec/Drops proves the deterministic rational rule; 7 new
  D2a vector files (269 vectors) cover the ordinary-NPC gap matrix, multi-attacker selection, drop
  rolls, spoil rounding and guaranteed/remainder, Adena/stack caps, warehouse fee/conservation,
  inventory capacity and NPC sale price/eligibility.

Remaining gaps recorded in `verification/c4/gap-report.md`: runtime death no-penalty/quartering context wiring and PvP player-vs-player kill credit (tracked by issue 295), servitor EXP penalty runtime hook (pure rule proven, no call site; G-05, issue 322), pet/summon reward shares, reference-emulator divergences, the JS-only `L2NODE_PROGRESSION_RATE` QA override, and the D2 open gaps: Grand Boss drop context (issue 336), DoT attacker-level recording (issue 293), native castle setTax/treasury-spend UI and castle ownership persistence (issue 317 residual), admin/free shop and line-cap/protocol edges (shop.buy_guards), recipe item references and catalog/stackable data gaps (issue 318; read-only baseline green, data fix open), canonical item/shop numeric audit (D2-11, issue 359), player-trade bot-vs-player policy deltas (D2-12, issue 360), enchant config (issue 321), enchant state guards (issue 347), item/pet metadata guards (issue 337), pickup conservation (issue 338), native economy feature gaps (issue 339), proven-helper wiring (issue 340), and the D3b residual gaps: weapon SA Miser/Cheap Shot cost modifiers (issue 331), hot heal x1.3/x1.5 execution (S2, issue 293) and pet/NPC/cold-bot shot supply (issue 293), and the D4 residual gaps: runtime fall damage/underground snap/barriers need a hot-path geodata/water model (issue 324) and RestartPoint locations 1/2/3, Die flags, recovery EXP, arena/escape destinations remain issue 295/323. The Lean asset inventory of the
eight promoted proof pairs is in `verification/c4/lean-assets.md` (three canonical, five promoted
prototypes now covered by `verify.sh` and `lean-verification.yml`).

### 8.4 Lean formalization depth (Reference Model v2.0)

The v1.0 coverage closure records which rules exist and what evidence exists; the v2.0 layer
records an explicit **Lean formalization depth** level per rule and its target:

| Level | Name | `leanStatus` | Meaning |
| --- | --- | --- | --- |
| A | proven-full | `proven` | Exact/deterministic semantics; Lean definition plus theorems establish full functional correspondence (spec/identity/known value/rounding/edge cases) with an explicit scope. |
| B | proven-component | `proven`, `proven-component`, `modeled-invariant` | Only invariants, properties or part of the function are proven; the limit is recorded explicitly. |
| C | math-model | `math-model` | f64/continuous/RNG rules: exact-rational or abstract model with proven bounds, monotonicity, rounding, clamp and known-value properties; bit-exact double/RNG behaviour stays tested-only under oracle vectors and is never claimed as proven. |
| D | data-invariant | `data-invariant` | Data/record/content rules: Lean schema or integrity predicates + data-audit evidence; rows are not formalized. |
| E | vector-only/out-of-scope | `not-applicable` | Explicitly approved (DEC/issue `approvalRef`) boundary with no Lean model. |

`leanStatus` is additive over v1.0 (`math-model`, `data-invariant`); `math-model` requires a
Lean module, non-empty theorem evidence and oracle vectors, and `data-invariant` also requires
`dataEvidence`. Baseline (develop `576a2e9de`): 316/316 rules annotated; current A 5 / B 177 /
C 0 / D 0 / E 0 / none 134; targets A 174 / B 36 / C 79 / D 27 / E 0; not-modeled 134 (exact 9,
f64-rational-rounding 33, rng-roll 13, data-schema 27, state-pipeline 52). The generated matrix
and the independent checker live at `verification/c4/lean-depth-matrix.{json,md}` and
`verification/c4/check-depth.py`; `--strict` requires 0 not-modeled rules and every rule at its
target level. The enforced target mapping is exact/state-pipeline -> A or B, f64-rational-rounding/rng-roll -> C, data-schema -> D, external-out-of-scope -> E or B; target B/C/D rules carry an explicit `limit` and target E requires `approvalRef`. **Final M5 integrated state (ec1b426e3):** current levels equal targets (A 83 / B 116 / C 89 / D 28 / E 0); **0 not-modeled, 0 below-target**; per-domain table and closure matrix in §8.5.

### 8.5 Final M5 closure: depth, modules, refinement and P2 matrix (historical M5/Goal v11 snapshot; see §8.10 for Goal v14 current truth)

Final integrated state on develop `ec1b426e3`: all 316 registry rules are at their target depth; **0 not-modeled and 0 below-target**. Current levels equal targets: A 83 / B 116 / C 89 / D 28 / E 0. E is unused (0 rules target E).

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

**C4Spec/refinement counts and module lists.** C4Spec: 5,008 audited theorems across the proof modules in the table below (plus the `C4Spec/Rounding.lean` model theorem); 4,977 at Goal v9 plus 31 Goal v11 model-sync audits (Combat +4: magic crit-branch theorems; Manor +27: accounting/settlement/config-window theorems). Aeneas refinement: 62 audited theorems in 8 modules (Economy, Enchant, Geodata, Progression, ShopPrice, Siege, Warehouse, WeightPenalty); 17 bridged rules (15 `proven`, 2 `partial`); 9 rules classified `refined`; both partial rules are explicit ceilings, and weight refinement is an explicit ceiling (`weight.penalty_grade_and_effects` is proven/full in `C4Spec.Stats` with `refinementStatus: none` while frozen-parity `C4Refinement.WeightPenalty` theorems remain on `inventory.weight_limit_and_penalty`); death v2.1 and party Aeneas refinement are intentionally deferred to Goal v15 one-pass clean-core runtime (do not bridge frozen legacy kernels). 4,699 rule theorem claims. Kernel counts: Progression 13, C4Lean 20, Economy 9, Combat 7, Stat 7, Geodata 9, Planner 9, Wish 11.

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
| Refinement bridge (Aeneas) | `C4Refinement/{Economy, Enchant, Geodata, Progression, ShopPrice, Siege, Warehouse, WeightPenalty}` (separate crate; see table below) |

**Refinement bridge modules.**

| C4Refinement module | Audited theorems |
| --- | ---: |
| `C4Refinement/Economy.lean` | 10 |
| `C4Refinement/Enchant.lean` | 7 |
| `C4Refinement/Geodata.lean` | 19 |
| `C4Refinement/Progression.lean` | 7 |
| `C4Refinement/ShopPrice.lean` | 2 |
| `C4Refinement/Siege.lean` | 1 |
| `C4Refinement/Warehouse.lean` | 11 |
| `C4Refinement/WeightPenalty.lean` | 5 |
| **Total** | **62** |

**P2 closure matrix.**

| P2 closure check | Final value | Command |
| --- | --- | --- |
| Registry / coverage matrix | 377 rows, 316 registry rules, 0 unmapped; catalog: 298/298 proposed IDs (284 exact + 12 alias + 2 out-of-scope); merge headings 2/2 (3 D3a targets); extras 20 (16 baseline-D1 + 1 baseline-D3 + 3 D8); D8 requirements 8/8; out-of-scope boundaries 12/12; registry rules 316/316 accounted | `python3 verification/c4/check-coverage.py --check` |
| jsRef symbol resolution | 2536/2536 claims resolve (0 absent) | `python3 verification/c4/check-jsref-symbols.py --check` |
| Oracle vectors | 102 files / 7,343 vectors; committed SHA-256 hashes match | `node verification/c4/gen-oracle-vectors.mjs --check` |
| Citations | 531 citations validated (411 divergences / 221 rules / 29 decisions; 2026-12-17 arbitration plus Goal v9 updates); forbidden-token scan clean | `python3 verification/c4/check-citations.py --check` |
| Reference divergences / table schemas | 411 divergences across 221 rules, 29 decisions (all 411 entries carry public citations, after the 2026-12-17 arbitration update + Goal v8/v9 reference closure); 14 tables / 5 audits | `node verification/c4/gen-crosscutting-catalog.mjs --check` |
| Theorem-audit closure | C4Spec 5,008, C4Refinement 62, kernels (Progression 13, C4Lean 20, Economy 9, Combat 7, Stat 7, Geodata 9, Planner 9, Wish 11), 4,699 rule claims across 6 projects; 0 unlisted, 0 unaudited | `python3 verification/c4/check-theorem-audits.py --check` |
| D2 data baseline | 195 source files match `d2-baseline.json` | `node verification/c4/data-audit/check_item_inventory_integrity.mjs --check` |
| Depth closure | 316/316 rules at target; 0 not-modeled, 0 below-target | `node verification/c4/gen-depth-matrix.mjs --check` + `python3 verification/c4/check-depth.py --check` |

**Classification and provenScope.** 162 `tested-only`, 24 `proven`, 9 `refined`, 51 `modeled-invariant`, 25 `data-verified`, 45 `open-gap`; `leanStatus` proven 137 / math-model 89 / proven-component 62 / data-invariant 28; `refinementStatus` none 299 / proven 15 / partial 2; 33 rules carry `provenScope` (30 full, 3 component: servitor.exp_penalty, warehouse.deposit_fee, shop.sell_price_and_guards); rows: 377 = 162 tested-only, 24 proven, 9 refined, 51 modeled-invariant, 28 data-verified, 91 open-gap, 12 out-of-scope.

**Limits.** Proofs cover exact integer/rational/abstract-model semantics over the stated domains; bit-exact f64 evaluation/rounding, RNG streams, data rows, SQLite transactions, packet ordering and runtime handlers remain vector- or runtime-tested and are recorded per rule (`limit`/`gapNotes`/`knownDivergences`). The clean-room spec and refinement crates do not depend on Aeneas or Mathlib; the eight verified Rust kernel pairs are Aeneas-extracted and audited separately. No runtime crate, data file or live save changed in the M5 depth pass; runtime gaps stay open and issue-linked. D-rule data inventory: 28 rules target D (D2 3, D5 1, D6 5, D7 18, D8 1); 28 carry `dataEvidence` and 28 carry `dataAudit` in the registry.

### 8.6 Goal v10 C4 Runtime Target Freeze (2026-12-18; historical snapshot — MSD-01..MSD-03 resolved by Goal v11; see §8.10 for Goal v14 current truth)

Goal v10 freezes the C4 reference target for Goal v14 clean-core runtime; it added no Rust runtime/data/model/vector changes (Goal v11 later synced the model/proofs/vectors to that target). The machine-checkable artifacts are `verification/c4/runtime-target-matrix.json` / `runtime-target-matrix.md` (generated by `verification/c4/check-runtime-target-matrix.mjs` from `runtime-target-decisions.json` and the registry/divergences/citations/depth/coverage/lean-assets/conformance sources), with the checker and its 30-case positive/negative selftest wired into `.github/workflows/c4-verification.yml` `c4-spec` (`--check` and `--selftest`); `check-reference-status.mjs --selftest` runs 28 cases.

- **Rule coverage/labels:** 316/316 rules labelled with one public-safe authority label — `C4-public` 250, `C4-internal-provisional` 36, `L2Solo-policy` 10, `explicit-ceiling` 11, `out-of-scope` 9 (target classes: `C4-canonical-public` 250, `C4-canonical-internal` 36, `L2Solo-policy` 9, `configurable` 1, `explicit-ceiling/default` 11, `out-of-scope` 9); 100 sparse rule overrides + 216 component/default rows (57 component + 159 default); statuses resolved 50 / runtime-handoff 237 / explicit-ceiling 20 / out-of-scope 9; confidence high 64 / medium-high 183 / medium 60 / not-applicable 9.
- **A1–A11:** A1 24 h/no-5-day clan-war target + public 5-day explicit ceiling; A2 clan-hall defaults/ceilings; A3 SA Magic Paralyze data/no -50%/order; A4 pet core + WIT/edge ceilings + L2Solo pet policy; A5 manor C4 accounting + timing ceiling + model-sync item MSD-01 (resolved by Goal v11: C4Spec/Manor + 38 manor.order_and_trade vectors synced); A6 R-D3a-1 block-first conditional perfect (perfect damage 1 and never crits), R-D3a-2 crit-before-resist in all branches (full-fail base 1 / half x0.5; crit+resisted = 4, crit+half = 2*base, crit+full = 4*base), R-D3a-3 symmetric spread matches, adjacent ceilings, model-sync items MSD-02/MSD-03 (resolved by Goal v11: C4Spec/Combat + 46 shield-block / 9 physical-skill / 14 magic-resist / 16 magic-formula / 13 rounding vectors synced); A7 Seven Signs C4-canonical/runtime, Olympiad/hero/Noblesse out-of-scope with numeric ceiling, cold-only bot clan 6-8, configurable siege scheduling, bot economy out-of-scope; A8 D2/data classifications; A9 runtime-adjacent handoffs/ceilings; A10 L2Solo policy boundary; A11 authority ledger. Full frozen rows: `verification/c4/runtime-target-matrix.md` §6 and `verification/c4/reference-arbitration.md`.
- **Sign-off:** `policy-boundary`, `A7` and `A10` signed-off by lead on 2026-12-18; required 3, pending 0, signed-off 3, rejected 0.
- **Separated debt/lag (Goal v11 historical snapshot; Goal v14 current in §8.10):** `formalProofDebt` 33 formal-only items (proof-debt 22 / runtime-dependent 11 / semantic-target 0; semantic blockers 0; 17 bridged = 15 proven + 2 partial; 9 refined; Enchant/Siege partial ceilings; weight canonical-vs-frozen split; death/party Aeneas deferral to Goal v13; no fake bridge); `runtimeOnly` 17 mismatch rules / 102 vectors / 0 new-finding with 19 crosswalk entries / 12 explained runtime-lag / 2 unsupported / 0 unapplied, 8 issue groups, blocking 79 PASS and tests 40/40; `modelSyncDebt` resolved (count 0; `readyForRuntime` true): MSD-01 `manor.order_and_trade`, MSD-02 `hit.shield_block` + `damage.physical_skill_resolution`, MSD-03 `magic.resist_outcome` + `damage.magic_formula` were synced in C4Spec/Combat, C4Spec/Manor, proofs and vectors by Goal v11.
- **Handoff:** Goal v14 clean-core runtime implements the frozen target; final Goal v12 policy decisions are lead-decided (no user sign-off; see §8.10 for Goal v14 current truth). No runtime/data/model/vector/conformance artifact changed in Goal v10; Goal v11 model-sync updates models/proofs/vectors and conformance records (see §8.7).

### 8.7 Goal v11 C4 Reference Model-Sync Freeze (2026-12-18; historical snapshot — superseded by §8.8 Goal v12 snapshot and §8.10 Goal v14 current truth)

> **Historical Goal v11 snapshot (2026-12-18).** Superseded by §8.8 Goal v12 snapshot and §8.10 Goal v14 current truth; counts and runtime-handoff wording in this section describe the Goal v11 model-sync freeze only.

Goal v11 syncs the frozen C4 reference models, proofs and oracle vectors to the Goal v10 runtime target for MSD-01..MSD-03 and resolves all three model-sync items (`modelSyncDebt` 0; `readyForRuntime` true); it adds no Rust runtime, data, live/save or conformance-adapter change. Roles: Goal v10 = target freeze, Goal v11 = model-sync freeze, Goal v13 = clean-core runtime. The Goal v14 clean-core runtime implements the synced target; the frozen conformance adapter/runtime still implements the previous JS/native behavior and is tracked as runtime-only lag (17 rules / 102 vectors, 0 new-finding).

**Current counts (Goal v11 model-sync freeze).** 316 registry rules; C4Spec **5,008** theorem audits (Combat +4, Manor +27) and C4Refinement **62** audits across 8 modules (17 bridged rules: 15 proven, 2 partial; 9 refined); **4,699** rule theorem claims (+31); 102 oracle-vector files / **7,343** vectors (+42); 531 citations; 411 reference divergences across 221 rules and 29 decisions; 377 coverage rows (12 non-rule coverage-boundary rows) / catalog 298/298; depth 316/316 (A 83 / B 116 / C 89 / D 28 / E 0; 0 not-modeled, 0 below-target); authority labels `C4-public` 250 / `C4-internal-provisional` 36 / `L2Solo-policy` 10 / `explicit-ceiling` 11 / `out-of-scope` 9; policy boundary 22 items / 5 scope rulings (6 component rows); lead sign-off `policy-boundary`/`A7`/`A10` = 3/3 (pending 0, 2026-12-18). Per-rule vector totals: `hit.shield_block` 46, `magic.resist_outcome` 14, `damage.physical_skill_resolution` 9, `damage.magic_formula` 16, `damage.rounding_and_minimum` 13, `manor.order_and_trade` 38, `manor.sow_chance` 11.

- **MSD-01 — Manor C4 accounting (resolved; target C4-public).** `C4Spec/Manor` and `manor-fishing-rift.json` (`manor.order_and_trade` 38 vectors) implement the frozen target: seed sales credit the castle treasury; 06:00 projected manor cost (`manorProjectedCost`, `manorReserve`) is reserved/debited; 20:00 settlement transfers 90% of purchased mature crops to the clan warehouse and refunds unspent reserved funds (`manorSettlement`); 5% cross-territory commission with floor rounding (`manorSellCommission`, `manorSellTreasuryDebit`); configuration window 20:00-06:00 (`manorConfigWindowStartMs` 72000000, `manorConfigWindowEndMs` 21600000, `manorConfigWindowAllowed`, `manorConfigureAllowedAt`); turnover boundary 72,360,000 ms = 20:06 anchored at 20:00 + 6-minute maintenance (`manorBoundaryMs` 72360000). Explicit ceilings: 20:00 vs 20:06 ordering, config-window boundary enforcement, fee/reward rounding edges. JS per-sale/no-fee/100% is a labelled L2Solo-policy fallback only (A10-13); `manorClaim` is a legacy policy fallback. Lean adds 27 Manor theorems (`manorConfigWindowAllowed_iff`, `manorConfigWindowAllowed_known`, `manorConfigureAllowedAt_iff`, `manorConfigureAllowedAt_known`, `manorProjectedCost_eq`, `manorReserveAllowed_iff`, `manorReserveAllowed_known`, `manorReserve_isSome_iff`, `manorReserve_fields`, `manorReserve_conservation`, `manorReserve_known`, `manorSellCommission_same`, `manorSellCommission_cross`, `manorSellCommission_known`, `manorSellCommission_le_cost`, `manorSellTreasuryDebit_same`, `manorSellTreasuryDebit_cross`, `manorSellTreasuryDebit_known`, `manorSellTreasuryDebit_bounds`, `manorSell_treasury_conservation`, `manorSell_debit_bounds`, `manorSettlement_transfer_conservation`, `manorSettlement_harvest_zero`, `manorSettlement_refund_eq`, `manorSettlement_refund_zero_of_over`, `manorSettlement_treasury_ge`, `manorSettlement_known`) and definitions `manorConfigWindowStartMs`, `manorConfigWindowEndMs`, `manorConfigWindowAllowed`, `manorConfigureAllowedAt`, `manorProjectedCost`, `ManorReserveOutcome`, `manorReserveAllowed`, `manorReserve`, `manorSellCommission`, `manorSellTreasuryDebit`, `ManorSettlementOutcome`, `manorSettlement`; updated same-name `manorSell_isSome_iff`, `manorSell_fields`, `manorSell_zero_reward_none`, `manorSell_reward_source`, `manorTurnover_known`, `manorBuy_known`.
- **MSD-02 — Shield block-first conditional perfect (resolved; target C4-internal-provisional).** `C4Spec/Combat` and vectors (`hit.shield_block` 46, `damage.physical_skill_resolution` 9) roll shield block first, then a conditional perfect-block roll only after a successful block; perfect block sets damage 1 and never crits; default conditional perfect rate 4% (`shieldConditionalPerfectRate`); rolls `[blockRoll, perfectRoll]` (and `[blockRoll, perfectRoll, spreadRoll, critRoll]`). JS/native 5% unconditional / Mobius 9% unconditional-first are recorded divergences (#293; #330 closed). Renamed `rollShield_perfect_takes_precedence` -> `rollShield_block_required_for_perfect`; `shieldConditionalPerfectRate` replaces `shieldPerfectBlockRate`; added `shieldChancesWith`; signatures `rollShield(shieldRate dexMod facing bow rollBlock rollPerfect)` and `resolvePhysicalSkill(... rollBlock rollPerfect rollSpread rollCrit)`; net theorem count unchanged.
- **MSD-03 — Magic crit x4 before resist in all branches (resolved; target C4-internal-provisional).** `C4Spec/Combat` and vectors (`magic.resist_outcome` 14, `damage.magic_formula` 16, `damage.rounding_and_minimum` 13): crit x4 applied before outcome scaling in every branch (full-failure base 1, half base x0.5, full base; crit+resisted = 4, crit+half = 2*base, crit+full = 4*base); outcome tree unchanged and independent of crit; `magicResistedDamage := 1`; renamed `magicResistedDamage_zero` -> `magicResistedDamage_one`; added `magicOutcomeBaseRaw`, `magicOutcomeDamage(base : Rat) (outcome : MagicOutcome) (magicCritical : Bool)` and `magicOutcomeDamage_crit_full` / `_crit_half` / `_crit_resisted` / `_crit_known_values` (Combat +4 audits); `magicOutcomeDamage_full` / `_half` / `_resisted` / `_half_ge_one` updated; outcome-tree proofs unchanged. Frozen adapter/runtime still implements JS/native magic damage (resisted 0, ignores crit): 4/14 target vectors fail (resisted 1 vs 0; crit-full 400 vs 100; crit-half 202 vs 51; crit-resisted 4 vs 0) = documented runtime-lag divergence `magic.resist_outcome#1` (#293), not a new finding.

**Conformance, blocking and crosswalk (Goal v11 historical snapshot; Goal v14 current in §8.10).** Conformance status pass 117 / fail 17 / unsupported 76 / not-executed 106; adapter 4,296 handled / 3,416 supported = 3,314 pass / 102 fail / 880 unsupported; existing-oracle 549 executed (7.48%; 626 file-level); union 3,911..3,911 / 7,343 (53.26%); mismatch 17 documented-divergence rules / 102 vectors with 0 new-finding; crosswalk 19 entries / 12 explained runtime-lag / 2 unsupported / 0 unapplied; existing tests 40/40. Blocking set is **79** rules (was 80): `magic.resist_outcome` is demoted with explicit justification (frozen adapter cannot apply R-D3a-2; re-promote after Goal v13 passes 14/14 with zero fail/unsupported plus lead approval). Formal proof debt is 33 items (proof-debt 22 / runtime-dependent 11 / semantic-target 0; 17 bridged = 15 proven + 2 partial; 9 refined; death/party Aeneas deferral to Goal v13). `modelSyncDebt` 0; `readyForRuntime` true; matrix checker selftest 30 cases; reference-status selftest 52 cases. No Rust runtime/data/live change.

### 8.8 Goal v12 C4 Reference Certainty Closure (2026-12-18; historical snapshot — superseded by §8.10 Goal v14 current truth)

Goal v12 finalizes every reference target and closes reference certainty for all 316 rules and A1–A11 (`status: reference-complete`, `semanticUnresolved: 0`, `modelSyncDebt: 0`, `readyForRuntime: true`, `readyForGoalV14: true`); it is lead-decided (no user sign-off) and adds no Rust runtime, data, live/save or conformance-adapter change. The runtime handoff is Goal v14 clean-core runtime. Decisions are in `runtime-target-decisions.json`; the generated matrix is `runtime-target-matrix.json`/`.md`; the drift guard is `check-runtime-target-matrix.mjs --check`/`--selftest`. Sections §8.6–§8.7 and the M5 snapshot above are historical; their runtime-handoff wording is superseded by Goal v13.

**Final authority ledger (316 rules):** `C4-public` 261 / `C4-internal-canonical` 39 / `L2Solo-policy` 16; target classes `C4-canonical-public` 261 / `C4-canonical-internal` 39 / `L2Solo-policy` 15 / `configurable` 1. The 36 internal labels are finalized as `C4-internal-canonical` (public-safe 1:1 internal four-build canonical). A7 top-level is `C4-public` / `resolved`; A10 top-level is `L2Solo-policy` / `resolved`; the three sign-off items `policy-boundary`, `A7` and `A10` are lead-decided and signed off on 2026-12-18 (no user sign-off). Rule-status tallies (resolved / runtime-handoff / data-handoff) = resolved 51 / runtime-handoff 263 / data-handoff 2.

**Finalized rules/defaults:**

- `craft.recipe_data` / `item.data_reference_integrity` — `C4-public` / `C4-canonical-public` / `data-handoff` #318/#359: 782-row recipe baseline (681 dwarven / 101 common, first-match lookup, duplicate scroll 5008 → recipe 138), 133 recipes reference 179 item ids absent from the local snapshot and all 179 exist in the full C4 item catalog (7,848 items); local snapshot reconciliation and canonical numeric audit are data-handoff #318/#359.
- `enchant.chance_and_safe` — `C4-public` / `C4-canonical-public` / `runtime-handoff` #321/#347: final defaults 40/66/52/54, safe max 3, full-body 4, strict `rng*100 < chance`, configurable `[Enchant]` overrides; partial refinement is post-runtime formal proof debt.
- `prototype.geodata_model` — `C4-public` / `C4-canonical-public` / `resolved`: C4-derivable integer primitives covered; A* heuristic is L2Solo-policy implementation guidance; functional gaps stay with `geodata.los`/`geodata.barrier_*` (#296/#357).
- `siege.castle_services_and_recovery` — `C4-public` / `C4-canonical-public` / `runtime-handoff` #212/#334: final fee/period/renewal/recovery/regalia/mercenary/support/mass-teleporter-delay target (30 s with a live life tower else 8 min; no weekly-rent protected reserve); partial refinement is post-runtime formal proof debt.
- `shop.castle_tax` — `C4-internal-canonical` / `C4-canonical-internal` / `runtime-handoff` #317: final display/charge tax, Aden tribute, treasury caps, reporter formula and anchor-script complement loading; exact parser keyword/token mapping is a recorded limitation.
- `clan_hall.auction_and_rent` — `C4-internal-canonical` / `C4-canonical-internal` / `runtime-handoff` #349: `nDay` pass-through default 7, 24 h processing/8 failed days, static per-hall table, top bid, 7-day lockout, auto-sale 7 days/10%, deposit flow; L2Solo simulation overlay labelled L2Solo-policy.
- `manor.order_and_trade` — `C4-public` / `C4-canonical-public` / `runtime-handoff` #348: final treasury accounting (06:00 reserve/debit, 20:00 90% transfer + refund, 5% floor commission, 20:00–06:00 window, 20:06 boundary 72,360,000 ms); JS fallback labelled L2Solo-policy.
- `sa.weapon_procs` — `C4-internal-canonical` / `C4-canonical-internal` / `runtime-handoff` #329: Magic Paralyze 120 s/activate_rate 20/lv_bonus_rate 1/WIT, bindings 5639→3075-1 5% and 6315/7718→3079-3 5%, no -50% speed modifiers, item-proc then effect-landing order.
- `servitor.exp_penalty` — `C4-public` / `C4-canonical-public` / `runtime-handoff` #322/#387: final EXP-only owner penalty in solo and party paths; public EXP+SP party split and four-build distributor observation recorded as divergences/limitations; blocking 46 vectors unchanged.
- `resurrect.pet` — `C4-internal-canonical` / `C4-canonical-internal` / `runtime-handoff` #295/#322: C4 power 200 read unclamped, effective full-restore default with `min(100%, (power+20)%, casterStatFactor*power%)`; exact WIT/stat table/slot mapping is a recorded limitation.
- **A2–A6** closed to final defaults (A2 #349, A3 #329, A4 #295/#322/#387, A5 #348, A6 #293/#343; A6 overall `C4-internal-canonical`).
- **Noblesse/Olympiad (all three rules):** `C4-internal-canonical` / `C4-canonical-internal` / `runtime-handoff` #350: Noblesse = subclass 75 + Path to a Noblesse (third-class not required), skills 325/326/327/1323–1327, items 7694/6842, Hero weapons 6611–6621 (PK-drop exempt); Olympiad = monthly 18 initial + 3/week (days 7/14/21/28), 20:00–24:00, 22 arenas, 45 s/180 s, eligible Noblesse + third-class + main class + points > 0, `min(floor(p1/3), floor(p2/3))` transfer, non-classed bonus 50, exchange > 50 @ 1000 GP/point, 1 hero/main class (match_count ≥ 5, wins ≥ 1; points then matches; exact tie → no hero; one-month status); targets from four-build reference skill data and public C4 patch notes.
- **Giran Arena (6 rules):** final L2Solo-policy non-C4 extension, `runtime-handoff` #332; extension models/vectors remain non-C4 spec; `restart.arena_death` cross-references #295.
- **9 L2Solo-policy + 1 configurable:** persist-all effect expiry across logout/relogin (L2Solo-policy, `runtime-handoff` #293), configurable raid balance defaulting to raw C4 Grand Boss overlay with optional 0.75 flag off, preserved pet damage-share/level-penalty/overcap/15 s PvP flag policies, and resolved beginner reward, QA preset, A* heuristic and bot town-travel policies.

**Formal proof debt and runtime-only lag (separate).** Formal proof debt: 33 formal-only items, 19 bridged (17 proven, 2 partial), 9 refined, 13 post-runtime proof-debt items, 3 optional P3 pure-Lean bridgeable follow-ups (`enchant.stat_scaling`, `req.bitmask_evaluator`, `damage.reflection`); `semanticUnresolved` 0; no fake bridge. `C4Refinement` reaches 68 audited theorems in 10 modules (new `C4Refinement/Servitor.lean` and `C4Refinement/HardCaps.lean`); C4Spec reaches 5045 theorem audits with 4742 rule theorem claims; no `sorry`/`admit`. Runtime-only lag: 17 mismatch rules / 102 vectors / 0 new-finding; crosswalk 19 entries / 12 explained runtime-lag / 2 unsupported; blocking 79 PASS (`magic.resist_outcome` advisory with crosswalk explanation); existing tests 40/40; conformance status 117 pass / 17 fail / 76 unsupported / 106 not-executed; adapter 4,296 handled (58.17%) / 3,416 supported (46.26%) = 3,314 pass / 102 fail / 880 unsupported; union 3,911 / 7,385 = 52.96%; 102 oracle-vector files / 7385 vectors; 547 citations; 417 divergences across 224 rules and 29 decisions; 377 coverage rows (12 non-rule coverage-boundary rows) / catalog 298/298; depth 316/316 (A 83 / B 116 / C 89 / D 28 / E 0). Goal v14 clean-core runtime implements the final target; no Rust runtime, data or live/save change is part of Goal v12.

**Verification (Goal v12).** `check-coverage.py --check` (377 rows / 316 rules; catalog 298/298), `check-citations.py --check` (547 citations; 102 vector files / 7385 vectors; forbidden-token scan clean), `gen-oracle-vectors.mjs --check`, `gen-d67-vectors.mjs --check`, `check-theorem-audits.py --check` (5045 C4Spec audits, 4742 claims, C4Refinement 68 audits / 10 modules), `gen-depth-matrix.mjs --check`, `check-depth.py --check --strict` (316/316), `check-runtime-target-matrix.mjs --check`/`--selftest`, `run-conformance.mjs --blocking` (79 rules PASS; existing tests 40/40), `git diff --check`.

### 8.9 Goal v13 C4 Reference Perfection (2026-12-18; historical baseline; retained historical evidence; superseded by §8.10 Goal v14 current truth)

> **Historical Goal v13 baseline.** Goal v13 closed reference perfection for all 316 rules and A1–A11; §8.1–§8.8 and the M5/Goal v9–v12 sections are earlier historical snapshots. Counts and runtime-handoff wording here are retained historical evidence and superseded by §8.10 Goal v14 current truth.

Goal v13 sets `status: reference-perfect`, `readyForRuntime: true`, `readyForGoalV14: true`, lead-decided sign-off 3/3 (`policy-boundary`, `A7`, `A10`; no user sign-off) and all nine readiness zero fields 0 (`semanticUnresolved`, `referenceLimitations`, `dataGaps`, `openUnresolvedDivergences`, `referenceProofDebt`, `explicitCeiling`, `C4OutOfScope`, `mediumConfidenceOpen`, `modelSyncDebt`). Authority labels: `C4-public` 257 / `C4-internal-canonical` 43 / `L2Solo-policy` 16; target classes: `C4-canonical-public` 257 / `C4-canonical-internal` 43 / `L2Solo-policy` 15 / `configurable` 1; statuses resolved 51 / runtime-handoff 265 / data-handoff 0; confidence high 79 / medium-high 237 / medium 0. Goal v13 makes no Rust runtime, data or live/save change; the runtime goal is Goal v14 clean-core runtime and the 10 `runtimeEquivalenceObligations` groups cover it separately from the final reference target. Depth stays 316/316 at target (A 83 / B 116 / C 89 / D 28 / E 0; 0 not-modeled, 0 below-target); coverage stays 377 rows / 316 rules with catalog 298/298.

**Lean/reference proof closure.** Reference proof obligations are 0; formal gates stay as audit evidence (standard axioms only, no `sorry`/`admit`, no fake bridge). C4Spec: 5,117 theorem audits (+72 A6/pet/resurrect/social vs prior 5,045). C4Refinement: 96 audits across 13 modules (new `C4Refinement/Combat.lean`, `C4Refinement/EnchantScaling.lean` and `C4Refinement/Requirements.lean`; bridges for damage.reflection integer split, enchant stat-scaling matk/armor/patk and requirements bitmask; 7 refinement claims; `referenceProofDebt` 0). Rule theorem claims: 4,821. Three P3 pure-Lean closures: `enchant.stat_scaling`, `req.bitmask_evaluator`, `damage.reflection`. The previous 33-item formal list is retired: 22 bridged (20 proven + 2 runtime-equivalence), 9 refined, and the remaining items are `runtimeEquivalenceObligations` for Goal v14 clean-core runtime (10 groups, RTO-01..RTO-10, covering 273 rule ids (all 265 runtime-handoff rules + 8 resolved rules with residual runtime-equivalence components): death/party Aeneas kernels, weight parity, enchant/siege kernels, physical hit and weapon-mask extraction, A6 combat runtime, SA/pet/enchant/siege/geodata runtime, full C4 data import/loader/DB, policy/configurable wiring, Noblesse/Olympiad/Hero runtime, and remaining alignment).

**Final targets.** A6 combat: shield block-first with 2 × DEX conditional perfect (perfect damage 1, no crit); magic crit ×4 before two-stage resist in every branch (helper offsets −130/−100, clamps [0,95]/[1,95], WIT² ratio, caster-state adjust 0/+160); magic crit `casterWIT × 0.5 × mCritRateMul + mCritRateAdd` with no armed gate; blow landing `min(80, positional × height × DEX × blowRate × (blowChanceParam+100)/100 × casterBlowMult)`; blow damage 6.0 crit-add, continuous spread, positional crit tables, no minimum-1 guard; double-precision with truncation at application; effect landing public/data target with explicit 80/50/40 defaults. SA: 120 s / 20 / 1 / WIT / 5% bindings, no −50% speed, item proc then effect landing, 15 s L2Solo compatibility policy. Pet 2179 WIT factor `1 + WIT bonus/100` (WIT 20 → 1.00, WIT 1 → 0.40, WIT 99 → 47.20; power 200 full at WIT ≥ 6, 80/84/88/92/96% at WIT 1–5); ineligible-pet eligibility defaults; mass 1254 range 200. Shop tax parser keyword/fields and final formulas; Noblesse/Olympiad/Hero final targets (subclass 75 + Path; skills 1323–1327 + 325/326/327; Harmony 250 / Symphony 400; Hero weapons 6611–6621; Olympiad 18+3/week, 20:00–24:00, 22 arenas, 45/180 s, exchange >40 cap 2000 @1000 GP/point, hero/standby +100, classless 50, transfer `min(floor(p1/3), floor(p2/3))`, match_count ≥ 5 / wins ≥ 1 / exact tie → no hero, season reset, post-C4 hero-skill script excluded, Hero weapon passives as PvP anchor); Giran Arena 6 rules L2Solo-policy non-C4 extension (#332); policy/configurable defaults final (persist-all effect expiry high, raid balance configurable flag off with optional 0.75, 15 s PvP flag).

**Data closure.** Full C4 snapshot 7,849 items = 7,838 public + 11 four-build-only; local 6,087; missing 1,762 (179 recipe + 64 quest); 782 recipes; 179 recipe ids and 64 quest ids present in the snapshot; 123 quest refs / 113 contract refs / 56 missing local; public recipe refs 7,779/634 vs canonical 6,865/533; stackable 5,455/2,394; numeric audit 11 price / 18 weight / NPC fee 325+457 / list 71 = 72 / NPC 7420; closure 0 against the snapshot; D2-11 audit pins `c4-full-item-snapshot.json`, `c4-full-recipe-snapshot.json`, `check_d2_reconciliation.mjs`, `d2-reconciliation-baseline.json`. Local import/loader/DB is a Goal v14 runtime-equivalence obligation.

**Divergences, vectors, conformance.** Divergence ledger v2: 417 divergences / 224 rules / 29 decisions (6 Noblesse/Olympiad folded; documented-final 193 / runtime-equivalence-obligation 186 / policy-final 24 / data-closed-by-c4-snapshot 14; `openUnresolvedDivergences` 0; all 29 decisions final with Goal v14 runtime wording). Vectors 7,428 across 103 files (+43 vs 7,385; includes 14 data reconciliation vectors in `d2-reconciliation.json` under non-blocking `shop.price_resolution`); citations 549. Blocking 75 (`hit.blow_land`, `magic.success_rate`, `resurrect.mass` and `resurrect.pet` demoted with crosswalk; `magic.resist_outcome` advisory); crosswalk 22 entries / 20 explained / 15 explained runtime-lag / 2 unsupported / 0 unapplied; mismatch 18 rules / 129 vectors / 0 new-finding; conformance pass 113 / fail 18 / unsupported 79 / not-executed 106; adapter 4,306 handled / 3,392 supported = 3,263 pass / 129 fail / 914 unsupported; union 3,887/7,428 (52.33%); existing C4 tests 40/40 unchanged; Rust tests read only non-A6 vectors.

**Verification (Goal v13).** `check-coverage.py --check` (377 rows / 316 rules; catalog 298/298), `check-citations.py --check` (549 citations; forbidden-token scan clean), `gen-oracle-vectors.mjs --check`, `gen-d67-vectors.mjs --check`, `check-theorem-audits.py --check` (5,117 C4Spec audits, 4,821 claims, 96 C4Refinement audits / 13 modules), `gen-depth-matrix.mjs --check`, `check-depth.py --check --strict` (316/316), `check-runtime-target-matrix.mjs --check` / `--selftest`, `check-reference-status.mjs --check` / `--selftest`, `data-audit/check_item_inventory_integrity.mjs --check`, `data-audit/check_d2_reconciliation.mjs --check`, `conformance/run-conformance.mjs --blocking`, `git diff --check`.

### 8.10 Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization (2026-12-18; current truth; complete/maximal; ready for Goal v15 one-pass clean-core runtime)

> **Current truth.** Goal v14 completes and maximizes the Lean reference model and the Aeneas bridge without changing Rust runtime, data, live/save or tests; the runtime goal is Goal v15 one-pass clean-core runtime. It supersedes the Goal v13 reference-perfection baseline (§8.9), which is retained as historical evidence.

**Reference-perfect baseline (retained).** `verification/c4/runtime-target-matrix.json`/`.md` (generated from `runtime-target-decisions.json`) keeps `status: reference-perfect`, 316/316 rules + A1–A11 final, all nine readiness zero fields 0 (`semanticUnresolved`, `referenceLimitations`, `dataGaps`, `openUnresolvedDivergences`, `referenceProofDebt`, `explicitCeiling`, `C4OutOfScope`, `mediumConfidenceOpen`, `modelSyncDebt`), `referenceProofDebt` 0, `readyForRuntime: true`, `readyForGoalV14: true` (Lean-completeness readiness) and `readyForGoalV15: true` (one-pass clean-core runtime readiness), with lead-decided sign-off 3/3 (`policy-boundary`, `A7`, `A10`; no user sign-off). Authority labels: `C4-public` 257 / `C4-internal-canonical` 43 / `L2Solo-policy` 16; target classes: `C4-canonical-public` 257 / `C4-canonical-internal` 43 / `L2Solo-policy` 15 / `configurable` 1; statuses resolved 51 / runtime-handoff 265 / data-handoff 0; confidence high 79 / medium-high 237 / medium 0. Depth stays 316/316 at target (A 83 / B 116 / C 89 / D 28 / E 0; 0 not-modeled, 0 below-target); coverage stays 377 rows / 316 rules with catalog 298/298. Goal v14 adds `leanCompleteness` to the decisions and generated matrix and introduces `verification/c4/lean-completeness-matrix.json`/`.md` plus the `verification/c4/lean-to-rust-handoff.json`/`.md` handoff pack.

**Lean completeness and bridge maximization.** `lean-completeness-matrix.json` classifies all 316/316 rules: lean-model-complete 43 / bridgeable-now 5 (all 5 bridged in Goal v14) / runtime-dependent-bridge 252 / policy 16. Every `none`/`partial`/`unsupported` Lean layer is classified and explained; `pureLeanGapsRemaining` 0; `fakeBridges` 0. Bridges move 22→27 (20→25 proven, 2 runtime-equivalence; 9 refined); all 5 `bridgeable-now` rules are bridged in Goal v14 — `geodata.los`, `prototype.geodata_model`, `summon.servitor_lifecycle`, `stats.vitals_and_load` and `effect.damage_reflection` (component scope where stated; full runtime pieces remain in RTO groups). New C4Refinement modules `Reflection.lean` (`reflectionSplit_eq_effect`, `melee_reflection_split_refines_reflection`) and `Vitals.lean` (`clamp_vital_index_refines`, `clamp_vital_index_lt`, helpers) plus extended `Geodata.lean` LOS theorems (`seeOverClear_eq_losSeeOver`, `see_over_clear_refines_losSeeOver`, `see_over_clear_refines_losDecision_near2d`) carry the bridge: 105 audits across 15 modules (up from 96 audits / 13 modules); C4Refinement axiom audit passed with 105/105 `#print axioms`, standard axioms only, no `sorry`/`admit`, 0 warnings. The 3 P3 pure-Lean closures are preserved (`damage.reflection`, `enchant.stat_scaling`, `req.bitmask_evaluator`).

**Pure-Lean model completions.** C4Spec starts from the 5,117-theorem baseline and adds 84 persist-all Effects theorems (buffs, debuffs, toggles, periodic DoT/HoT/mana state, remaining expiry, phase and restore order: `PersistAllEffect`, `PeriodicState`, `persistAllEffects`, `pruneAllEffects`, `serializeAllOne`, `deserializeAllOne` and their invariants), 67 Pvp/Shots/Economy general invariants (`pvp.kill_tally` complete kill-outcome partition, `shot.item_grade_compatibility` general iff/known tables, `shop.castle_tax` exact floor-quotient and general quoteChanged), and the model-lean-2 second-wave general invariants (169 declared: 160 rule-mapped — Combat 30, WeaponSets 60, Pet 35, Social 30, Economy 5 — plus 9 helper lemmas); final exact totals: 5,437 C4Spec audits and 5,152 rule theorem claims (5,084 C4Spec + 68 C4Refinement). C4Spec has 61 modules / 61 proof modules, standard axioms only, no `sorry`/`admit`, 0 warnings and 0 unlisted/unaudited declarations after final sync.

**Runtime handoff (Goal v15 one-pass clean-core runtime).** 10 groups / 273 rule ids (+1 non-RTO residual enchant.stat_scaling#1): `RTO-01..RTO-10` cover 265 runtime-handoff rules + 8 resolved rules with residual runtime-equivalence components; `enchant.stat_scaling#1` stays outside RTO as a handoff note. `verification/c4/lean-to-rust-handoff.json` + `.md` carries the per-RTO/rule handoff: Lean spec/defs, canonical constants/defaults, expected vectors, edge/invariant list, acceptance criteria, implementation notes, pass order/dependencies and the blocking re-promotion plan. Runtime pass order: data/loader → combat/A6 → SA/pet → death/party/Q402/expMul/overhit → weight/shop/clan/etc → Noblesse/Olympiad/Hero → conformance/blocking re-promotion + Aeneas closure. Blocking re-promotion (after runtime alignment, adapter/conformance parity and lead approval): `magic.resist_outcome`, `hit.blow_land`, `magic.success_rate`, `resurrect.mass`, `resurrect.pet` and the other advisory RTO-05/RTO-10 rules.

**Data closure, divergences, vectors and conformance.** Full C4 snapshot 7,849 items = 7,838 public + 11 four-build-only; local 6,087; missing 1,762 (179 recipe + 64 quest); 782 recipes; 179 recipe ids and 64 quest ids present in the snapshot; 123 quest refs / 113 contract refs / 56 missing local; public recipe refs 7,779/634 vs canonical 6,865/533; stackable 5,455/2,394; numeric audit 11 price / 18 weight / NPC fee 325+457 / list 71 = 72 / NPC 7420; closure 0 against the snapshot; D2-11 audit pins `c4-full-item-snapshot.json`, `c4-full-recipe-snapshot.json`, `check_d2_reconciliation.mjs`, `d2-reconciliation-baseline.json`; local data import/loader/DB is a Goal v15 one-pass clean-core runtime obligation. Divergence ledger v2: 417 divergences / 224 rules / 29 decisions (6 Noblesse/Olympiad folded; documented-final 193 / runtime-equivalence-obligation 186 / policy-final 24 / data-closed-by-c4-snapshot 14; `openUnresolvedDivergences` 0; all 29 decisions final with Goal v15 one-pass clean-core runtime wording). Vectors 7,428 across 103 files (+43 vs 7,385; includes 14 data reconciliation vectors in `d2-reconciliation.json` under non-blocking `shop.price_resolution`); the `effects.json` `restore-filter-expired` vector is now aligned to the persisted schema (clean model keeps `debuff1`, drops `dot1`; `buff2` expired; same 5 restored keys) after the generator fix. Citations 549. Blocking 75 PASS (`hit.blow_land`, `magic.success_rate`, `resurrect.mass` and `resurrect.pet` demoted with crosswalk; `magic.resist_outcome` advisory); crosswalk 22 entries / 20 explained / 15 explained runtime-lag / 2 unsupported / 0 unapplied; mismatch 18 rules / 129 vectors / 0 new-finding; conformance pass 113 / fail 18 / unsupported 79 / not-executed 106; adapter 4,306 handled / 3,392 supported = 3,263 pass / 129 fail / 914 unsupported; union 3,887/7,428 (52.33%); existing C4 tests 40/40 unchanged; Rust tests read only non-A6 vectors.

**Verification (Goal v14).** `check-coverage.py --check` (377 rows / 316 rules; catalog 298/298), `check-citations.py --check` (549 citations; forbidden-token scan clean), `gen-oracle-vectors.mjs --check`, `gen-crosscutting-catalog.mjs --check`, `check-theorem-audits.py --check` (5,437 C4Spec audits, 5,152 claims, 105 C4Refinement audits / 15 modules), `gen-depth-matrix.mjs --check`, `check-depth.py --check --strict` (316/316), `check-runtime-target-matrix.mjs --check` / `--selftest` (197 cases; includes Lean-completeness-matrix and handoff-pack validation), `check-reference-status.mjs --check` / `--selftest` (102 cases), `data-audit/check_item_inventory_integrity.mjs --check`, `data-audit/check_d2_reconciliation.mjs --check`, `bash verification/check-proofs.sh c4-spec`, `bash verification/check-proofs.sh c4-refinement`, `conformance/run-conformance.mjs --blocking`, `git diff --check`.

## 9. Promoted prototype pairs — combat, stat, geodata, planner, wish

These five pairs were previously runtime-wired prototypes outside `verify.sh`, `check-proofs.sh`,
`extract-lean.sh` and the Lean CI path filters. They are promoted in this change: each now has a
checked-in root module (`CombatLean.lean`, `StatLean.lean`, `GeodataLean.lean`,
`PlannerLean.lean`, `WishLean.lean`), an Aeneas-generated model that matches fresh extraction
byte-for-byte, `Proofs.lean`, and a `CheckAxioms.lean` that audits every theorem. The geodata model
was regenerated from Aeneas so its generated namespace is `l2_geodata_verified` (no hand-edit), and
`GeodataLean/Proofs.lean` opens that namespace while keeping its proof namespace
`GeodataLean.Proofs`.

| Pair | Verified crate | Lean crate | Theorems | Axiom audit | Extraction drift | CI |
|---|---|---|---:|---|---|---|
| combat | `crates/l2-combat-verified` | `crates/l2-combat-lean` | 7 | 7/7 standard | byte-for-byte | `promoted-lean-proofs` matrix |
| stat | `crates/l2-stat-verified` | `crates/l2-stat-lean` | 7 | 7/7 standard | byte-for-byte | `promoted-lean-proofs` matrix |
| geodata | `crates/l2-geodata-verified` | `crates/l2-geodata-lean` | 9 | 9/9 standard | byte-for-byte | `promoted-lean-proofs` matrix |
| planner | `crates/l2-planner-verified` | `crates/l2-planner-lean` | 9 | 9/9 standard | byte-for-byte | `promoted-lean-proofs` matrix |
| wish | `crates/l2-wish-verified` | `crates/l2-wish-lean` | 11 | 11/11 standard | byte-for-byte | `promoted-lean-proofs` matrix |

All 43 prototype theorems depend only on `propext`, `Classical.choice`, `Quot.sound`; no Lean
crate contains `sorry` or `admit`. Each verified Rust crate is a Cargo workspace member with inline
`#[cfg(test)]` tests, so `cargo test --workspace --locked` (and the `progression-core` CI job) runs
them; `VERIFY_KEYS` defaults to all eight pairs in `verification/verify.sh`. Each matrix job builds
one prototype Lean project per runner to avoid materializing five ~7.3 GB Mathlib trees on one
runner.

### 9.1 Combat — `l2-combat-verified` / `crates/l2-combat-lean`

| Verified function | Lean theorem(s) | Proven property |
|---|---|---|
| `whole_pull` | `whole_pull_spec` | result `≥ 1`; input `≥ 1` is preserved |
| `clamp_hit_chance_permille` | `clamp_hit_chance_spec` | result in `[200, 980]` for every `u64` |
| `clamp_magic_success_centipct` | `clamp_magic_success_spec` | result in `[100, 9900]` for every `u64` |
| `melee_reflection_split` | `melee_reflection_split_spec` | bow redirects nothing; `out_damage ≤ damage`, `reflected ≤ damage`, `reflected ≤ max_hp`, `out_damage + reflected ≤ damage` (under `damage * percent ≤ u64::MAX`) |
| `owner_hate_cap` | `owner_hate_cap_spec` | `cap ≤ pet_damage`; tight (`pet_damage < cap + owner_hit`) when `owner_hit > 0` |
| `pack_factor_2000` | `pack_factor_2000_spec` | for `1 ≤ k ≤ 1e9`: `(k+1)*1000 ≤ result ≤ 2*k*1000` |
| `spot_penalty_score` | `spot_penalty_score_spec` | result `≤ 500`; `≤ 250` when `solo_safety = false` |

- **Runtime wiring:** `l2-matchup-core` calls `whole_pull` and `clamp_hit_chance_permille`;
  `l2-hot-combat-core` calls `clamp_hit_chance_permille` and `melee_reflection_split`.
- **D3a crit/night wiring:** the hot crit-rate/crit-damage/magic-crit/night paths are f64/RNG
  tested-only and add no Lean helper. `clamp_hit_chance_permille` remains the proven hit-chance
  bound; the night context wiring (`position_context` -> `hit_chance`) is pinned by `hit-crit.json`
  and deterministic day/night player+bot tests, while NPC melee night wiring uses the same shared
  helper and is inspection-only. The proven `melee_reflection_split` is still called only with
  `reflect_pct = 0` in production callers (open under issue 330).
- **D3 coverage pass proof status:** `hit.physical` and `damage.reflection`/`effect.damage_reflection` carry CombatLean proven-component evidence; `hit.cast_break`/`damage.life_steal` gaps remain open under issues 293/345; Goal v11 MSD-02 syncs the `hit.shield_block` target model/vectors in C4Spec/Combat (46 vectors), while frozen runtime/adapter gaps remain under #293 (issue 330 closed); `C4Spec/Enchant.lean` (18 D3 scaling theorems) and `C4Spec/Requirements.lean` (26 theorems) are clean-room models without Aeneas refinement.
- **Tested only / not proven:** the continuous expected-hit `f64` formulas and other `f64` wrappers
  in `l2-matchup-core` / `l2-hot-combat-core`; the discrete `clamp_magic_success_centipct`,
  `owner_hate_cap`, `pack_factor_2000` and `spot_penalty_score` functions are exact runtime-tested
  specifications of rules whose continuous counterparts stay in `f64`, and they are not called on
  the hot runtime path. `melee_reflection_split_spec` assumes the product fits in `u64` (C4 values
  do).
- **Limitations:** the overflow-fit precondition above; combat `f64` parity stays covered by crate
  tests and C4 reference vectors, not by Lean.

### 9.2 Stat — `l2-stat-verified` / `crates/l2-stat-lean`

| Verified function | Lean theorem(s) | Proven property |
|---|---|---|
| `clamp_effective_base_stat` | `clamp_effective_base_stat_spec` | result `≥ 1`; raw values `≥ 1` preserved |
| `clamp_vital_index` | `clamp_vital_index_spec` | for `1 ≤ table_len`, index `< table_len` (panic-freedom) |
| `clamp_magic_crit_permille` | `clamp_magic_crit_permille_spec` | result `≤ 300` for every `i64` |
| `clamp_positive_stat` | `clamp_positive_stat_spec` | result `≥ 1`; raw values `≥ 1` preserved |
| `clamp_nonneg_stat` | `clamp_nonneg_stat_spec` | non-positive raw maps to `0`; non-negative raw preserved |
| `requirements_bitmask_holds` | `requirements_bitmask_unconditional`, `requirements_bitmask_shield_required` | zero requirement flags always pass; `REQ_FLAG_SHIELD` set with no shield always fails |

- **Runtime wiring:** `l2-stat-core` imports and calls all six verified functions. On the hot server path, only `player_regen_tick_amounts` and `REGEN_TICK_SECONDS` are consumed (by `game_server/stat_sources.rs`); the 68-stat `l2-stat-core` evaluation path and `requirements_bitmask_holds` have no hot caller (issue 346). The C4Spec/Requirements.lean model (26 theorems) gives a full seven-flag bitmask and condition truth table, but no refinement theorem links it to the Rust helper or to hot `UserInfo` stat/requirement checks.
- **Tested only / not proven:** the full branch-by-branch equivalence of `requirements_bitmask_holds`
  for every weapon/armor/set/shield flag combination (only the two claims above are proven); the
  `f64` stat accumulation/multiplier logic, class vital tables and C4 reference data in
  `l2-stat-core` and `l2-c4-rules-core`; requirement matching against actual gear catalogs.
- **Limitations:** the two bitmask theorems are specific properties, not a full functional
  specification of `numbersPass`; the verified surface is integer/bitmask clamping and those two
  claims.

### 9.3 Geodata — `l2-geodata-verified` / `crates/l2-geodata-lean`

| Verified function | Lean theorem(s) | Proven property |
|---|---|---|
| `decode_cell_z` | `decode_cell_z_spec` | total; output in `[-16384, 16376]` and a multiple of 8 |
| `decode_cell_nswe` | `decode_cell_nswe_spec` | total; output in `[0, 15]` |
| `cell_step_allowed` | `cell_step_allowed_spec`, `cell_step_closed_or_steep_rejected` | exact iff `(from_nswe & exit) ≠ 0 ∧ to_nswe ≠ 0 ∧ to_z - from_z ≤ 64`; blocked destination or climb `> 64` is rejected |
| `block_index_in_region` | `block_index_in_region_spec` | total; output `< 65536` for all `u32` pairs |
| `cell_in_block` | `cell_in_block_spec` | total; output `< 64` for all `u32` pairs |
| `vertical_heuristic_units` | `vertical_heuristic_units_spec`, `vertical_heuristic_symmetric` | multiple of 16; 0 at goal; exact ceiling steps; symmetric in its endpoints |
| `see_over_clear` | `see_over_clear_spec` | total; `true ↔ cur_z - ref_z ≤ 64` |

- **Runtime wiring:** `l2-geodata-core` imports and calls all seven verified functions; `l2-server`
  geodata paths use `l2-geodata-core`.
- **Tested only / not proven:** A* search/priority-queue behavior, path reconstruction, straight-walk
  and multi-point LOS loops, barrier/obstacle and virtual-obstacle data, region/cell layer storage
  and map loading in `l2-geodata-core`. Only the integer primitives above are proven.
- **Limitations:** the generated model uses Aeneas's namespace `l2_geodata_verified`; the proof
  namespace remains `GeodataLean.Proofs`. Theorems are stated over the Aeneas `Std` scalar types
  (`U16`/`U32`/`I32`).

### 9.4 Planner — `l2-planner-verified` / `crates/l2-planner-lean`

| Verified function | Lean theorem(s) | Proven property |
|---|---|---|
| `deep_blue_penalty_capped` | `deep_blue_penalty_capped_spec`, `deep_blue_penalty_monotone` | total; in `[0, 100]`; exact bands (0 below gap 9, 100 at gap ≥ 20, `(gap-8)*9` between); non-decreasing in killer level |
| `voluntary_hunt_band_ok` | `voluntary_hunt_band_ok_spec`, `voluntary_hunt_band_economic_superset` | raids and non-positive levels admitted; exact `-7` / `-15` thresholds otherwise; economic band is a superset of ordinary band |
| `solo_safe_level_ok` | `solo_safe_level_ok_spec` | raid/hard-party always false; otherwise exact `target_level ≤ solo_bound` |
| `max_source_level_ok` | `max_source_level_ok_spec` | uncapped searches and raids admitted; otherwise exact `target_level ≤ max_source_level` |
| `spot_suitable_density_ok` | `spot_suitable_density_ok_spec` | total across all `u32` (no `eligible * 4` overflow); exact density predicates |
| `spot_habit_fnv_step` | `spot_habit_fnv_step_total` | total/panic-free for all `u32` |
| `mulberry_mix` | `mulberry_mix_total` | total/panic-free for all `u32` |

- **Runtime wiring:** `l2-planner-core` imports and calls all seven verified functions (including its
  `deep_blue_rule`, hunt-band/level gates, spot suitability and `spot_habit_roll`).
- **Tested only / not proven:** spot ranking/scoring, gear acquisition planning, expected drop
  value `f64` math, `HABIT_BAND` comparisons, source routes and habit-band parity with JS; the FNV
  step and Mulberry finalizer are proven total/panic-free only (distribution/parity is tested, not
  proven).
- **Limitations:** the proofs cover the integer gate predicates and totality, not the search/ranking
  algorithms built on top of them.

### 9.5 Wish — `l2-wish-verified` / `crates/l2-wish-lean`

| Verified function | Lean theorem(s) | Proven property |
|---|---|---|
| `remaining_quantity` | `remaining_quantity_spec` | total for all `u64`; `used_physical ≤ free_physical`; `used_incoming ≤ accepted_incoming`; `used_physical + used_incoming + to_order = required`; `to_execute = used_incoming + to_order` |
| `cash_charge` | `cash_charge_spec` | never panics; result equals `price - reserved` (natural difference) and `≤ price` |
| `allocate_item_stock` | `allocate_item_stock_spec` | under inventory-fit and prior-claim preconditions: no double-spend, monotone `used`, exact claim conservation |
| `merge_used_bound` | `merge_used_bound_spec` | monotone merge of two claims; preserves any inventory cap that bounds both inputs |
| `ceil_batches` | `ceil_batches_spec` | for divisor `≥ 1` and `amount < u64::MAX`: covers `amount` and is tight |
| `command_draws` | `command_draws_spec` | same coverage/tightness for native command draws |
| `is_better_rank` | `is_better_rank_irrefl`, `is_better_rank_asymm`, `is_better_rank_trans` | strict partial order (irreflexive, asymmetric, transitive) for the lexicographic comparator |
| `merged_branches` | `merged_branches_base_spec` | base cases `kinds ≤ 1` or `batches = 0` return `1` without panic |
| `scale_until_success` | `scale_until_success_spec` | expected cost `≥ cost`; equals `cost` at `10000` bps (under `cost * 10000 ≤ u64::MAX`) |

- **Runtime wiring:** `l2-wish-core` imports and calls `allocate_item_stock` (which internally calls
  `remaining_quantity`), `ceil_batches`, `command_draws`, `merge_used_bound` and `merged_branches`;
  `l2-wish-core` is a direct `l2-server` dependency.
- **Tested only / not proven:** the general recursion of `merged_branches` for `kinds = 2,
  batches > 0` (the runtime branch-count path), `cash_charge`, `is_better_rank` and
  `scale_until_success` whose runtime counterparts in `l2-wish-core` are separate `f64`/ordering
  implementations (for example `admit.rs` cash charge, plan ranking and `until_success` scaling),
  plus the wish-network search, branch enumeration and candidate ranking as a whole.
- **Limitations:** no end-to-end optimality or completeness claim for the wish solver; only the
  listed discrete invariants are proven.
