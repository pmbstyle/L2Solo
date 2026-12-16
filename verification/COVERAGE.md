# Verification coverage report — EXP / level progression

This report is deliberately explicit about what is machine-proven, what is only tested, and what is
outside the Aeneas scope. No claim below is stronger than the linked theorem or test.

## 1. Proven in Lean 4 (Aeneas-extracted from `crates/l2-progression-verified/src/lib.rs`)

All 10 theorems are in `crates/l2-progression-lean/ProgressionLean/Proofs.lean`, build with Lean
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
| `expRate` / `spRate` / preset multipliers, `EffectStats expMul`, `Math.round` of the awarded EXP/SP | Runtime award path; QA vectors `exp.soloKill` (11 cases, full JS ordering `level^2 -> gap -> solo share round -> share*rate*expMul`) consumed by `exp_solo_kill_rate_vectors_match_rust`, and `exp.party.cutoff` consumed by `exp_party_cutoff_vectors_match_rust`; generator `scripts/testing/generate-c4-parity-vectors.js`, provenance `docs/testing/c4-parity-vectors.md` | `f64` rate math and rounding; outside the integer core. |
| SP addition (no cap) | Runtime saturating add | No cap/level semantics in `ProgressionCap`; SP conservation is trivial `saturating_add` and not included in this crate. |
| Runtime wiring (player-kill path only) | Merged `pmbstyle/L2Solo#419` (`67f4cf07f`): `crates/l2-server/src/game_server/progression.rs` calls `effective_level_cap` + `resolve_exp_progression` in `grant_kill_experience` (implementation commits 1c0f6d040 / 8f213dc60 / 78c9ef9fa / 33019e2e3). Quest (`persistence.rs::apply_quest_step`), cold (`living_world.rs`) and admin paths still duplicate level-up logic and remain follow-ups; they do not call the verified core yet. | The verification worktree intentionally does not edit `crates/l2-server`; wiring is coordinated so runtime calls the verified core instead of duplicating it. |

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
- `f64` combat/stat/gap/base formulas (existing Lean work covers separate integer stat/combat
  primitives in `crates/l2-*-verified`; see `crates/README.md`).

## 5. Known limitations and follow-ups

1. `maximum_allowed_experience` returns `None` when `cap >= table.length`; JS throws in that case.
   Callers must validate `cap < table.length` (C4: `cap <= 78` with the 80-entry table).
   `level_for_experience` degrades a missing upper bound to a zero EXP cap instead of panicking;
   with a valid C4 table this branch is unreachable.
2. `level_for_experience` treats a missing threshold index as 0 (matching JS `|| 0`); this differs
   from a hypothetical strict table error but matches the reference for all valid configs.
3. Note: the proof is for the integer core only. The runtime call site must actually call
   `resolve_exp_progression` / `apply_exp_award` / `level_for_experience`; the player-kill path
   does so after merged `pmbstyle/L2Solo#419` (`67f4cf07f`), and the rebased verification branch no
   longer duplicates the crate source files (they are in the base). Quest/cold/admin paths are
   follow-ups and are not claimed as wired.
4. Follow-ups: wire quest EXP (`persistence.rs::apply_quest_step`, currently an uncapped level-up
   loop), cold-bot progression (`living_world.rs`), and admin set-level to the same helpers; add
   `Progression.contentCap` validation. The QA parity consumers for `exp.soloKill` and
   `exp.progressionCap` are now in `crates/l2-server/tests/c4_parity_vectors.rs`
   (`exp_solo_kill_rate_vectors_match_rust`, `exp_progression_cap_vectors_match_rust`).

Note on QA parity suite: the `c4_parity_vectors.json` / `c4_parity_vectors.rs` files are part of this
repository's QA regression program (the QA regression-matrix change). Consumers in
`crates/l2-server/tests/c4_parity_vectors.rs` are `exp_mob_reward_vectors_match_rust`,
`exp_acquired_base_vectors_match_cold_progression`, `exp_table_and_level_boundary_vectors_match_rust`,
`exp_party_cutoff_vectors_match_rust`, `exp_solo_kill_rate_vectors_match_rust` and
`exp_progression_cap_vectors_match_rust`; `exp.gremlin` and `exp.realDataMobs` are metadata/source
rows whose real-data expectations are embedded in `exp.acquiredExp`, `exp.mobRewards` and
`exp.soloKill`. Our 20,471-row `js_progression_vectors.tsv` is the broad authoritative integer-core
matrix; the QA fixture is the compact end-to-end float/integer golden set (no duplicate consumers
are planned).
