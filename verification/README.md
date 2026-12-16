# Verified pure cores: Aeneas + Lean 4 (EXP progression, C4 rules, economy)

Reproducible formal-verification pipeline for three pure safe integer Rust cores:

| Verified crate | Lean crate | Theorems | Domain |
|---|---|---|---|
| `crates/l2-progression-verified` | `crates/l2-progression-lean` | 10 | EXP cap/award/level progression |
| `crates/l2-c4-rules-verified` | `crates/l2-c4-rules-lean` | 19 | hard stat caps, base-stat index, death EXP brackets + interval/rounding, weight penalty, enchant chances, servitor/henna/raid-curse, NPC sell floor |
| `crates/l2-economy-verified` | `crates/l2-economy-lean` | 9 (8 functions + 1 composition) | Adena/stack/warehouse/enchant conservation, siege gatekeeper delay |

The Lean 4 models are extracted from the real Rust crates by Charon + Aeneas (not hand-written
copies). Every function in the proven tables of [`COVERAGE.md`](COVERAGE.md) (§1, §6.1, §7.1) has
machine-checked Lean theorems with no `sorry`, no `admit` and no non-standard axioms; functions
listed there as tested-only are covered by crate tests and C4 reference/parity vectors instead.
Runtime call sites are described per core in `COVERAGE.md`; the merged player-kill EXP path, C4
rules re-exports and persistence/enchant helpers already call the verified crates (follow-ups are
explicit there).

## Pinned toolchain

| Tool | Version | Notes |
|---|---|---|
| Charon | 0.1.338 (`3f69bd9f4c823f77943875ae377a43b7e2c3117a`) | bundled in the Aeneas tarball; matches Aeneas `charon-pin` |
| Aeneas | `nightly-2026.12.11-0a8562f` | Lean backend bundled in `backends/lean` |
| Rust for Charon | `nightly-2026-11-25` | from Charon `rust-toolchain` (needs `rustc-dev`, `llvm-tools`, `rust-src`) |
| Lean 4 / Lake | 4.36.0 (commit `611c117`) / Lake 5.0.0 | `crates/l2-*-lean/lean-toolchain` = `leanprover/lean4:v4.36.0` |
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
| `crates/l2-progression-lean/ProgressionLean/L2ProgressionVerified.lean` | Aeneas-generated Lean model (checked in, drift-checked). |
| `crates/l2-progression-lean/ProgressionLean/Proofs.lean` | 10 Lean theorems and loop invariant proof. |
| `crates/l2-progression-lean/ProgressionLean/CheckAxioms.lean` | `#print axioms` audit for all 10 theorems. |
| `crates/l2-c4-rules-verified/` | Pure safe Rust C4 integer rules (stat caps, base-stat index, enchant scaling/chances, death EXP bps, weight penalty, servitor/henna/raid-curse, NPC buy price). |
| `crates/l2-c4-rules-lean/C4Lean/L2C4RulesVerified.lean` | Aeneas-generated Lean model (checked in, drift-checked). |
| `crates/l2-c4-rules-lean/C4Lean/Proofs.lean` | 19 Lean theorems covering the C4 rule functions and death EXP interval/rounding (see `COVERAGE.md` §6). |
| `crates/l2-c4-rules-lean/C4Lean/CheckAxioms.lean` | `#print axioms` audit for all 19 C4-rule theorems. |
| `crates/l2-economy-verified/` | Pure safe Rust C4 economy/inventory/warehouse/enchant/siege-delay conservation core. |
| `crates/l2-economy-lean/EconomyLean/L2EconomyVerified.lean` | Aeneas-generated Lean model (checked in, drift-checked). |
| `crates/l2-economy-lean/EconomyLean/Proofs.lean` | 9 Lean theorems: 8 for the public economy functions plus 1 deposit→withdraw composition theorem over a Lean-defined helper (not a Rust export); see `COVERAGE.md` §7. |
| `crates/l2-economy-lean/EconomyLean/CheckAxioms.lean` | `#print axioms` audit for all 9 economy theorems. |
| `crates/l2-c4-spec-lean/` | Hand-written clean-room C4 reference specification (Lean 4.36, no Aeneas, no Mathlib): progression cap/award/level, EXP base/gap/overhit/pipeline, party bonus/cutoff/shares, death penalty brackets/contexts, resurrection restore percent, quest scaling; 217 proven theorems in `C4Spec/Proofs/`, `C4Spec/CheckAxioms.lean` audits them all. |
| `crates/l2-c4-refinement-lean/` | Aeneas bridge importing `C4Spec` plus the generated `l2-progression-lean`, `l2-c4-rules-lean` and `l2-economy-lean` models; proves 9 refinement theorems for progression and death-penalty rules (`C4Refinement/Progression.lean`, `C4Refinement/DeathPenalty.lean`). |
| `verification/c4/` | C4 progression & rewards rule registry, public citations, machine-checkable oracle vectors, deterministic generator, citation/vector drift checker, gap report and Lean asset inventory (`README.md`, `rule-registry.json`, `citations.json`, `oracle-vectors/`, `gen-oracle-vectors.mjs`, `check-citations.py`, `gap-report.md`, `lean-assets.md`). |
| `verification/extract-lean.sh` | Generic Charon + Aeneas re-extraction / drift check: `extract-lean.sh <progression|c4-rules|economy> [--check]`. |
| `verification/extract-progression.sh`, `extract-c4-rules.sh`, `extract-economy.sh` | Stable per-core wrapper entry points around `extract-lean.sh`. |
| `verification/check-proofs.sh` | Lean build, static `sorry`/`admit` scan, `#print axioms` audit; optional arg `progression` (default), `c4-rules`, `economy`, `c4-spec`, `c4-refinement`, `c4` (both C4 targets), or `all` (original three cores). |
| `verification/gen-js-vectors.mjs` | Regenerate/check JS parity vectors from commit `b7df731ac`. |
| `verification/f64-parity-probe.mjs` | Reproducible probe for the f64 gap-factor rational/fixed-point discrepancy (why f64 stays runtime-tested-only). |
| `verification/verify.sh` | One-shot pipeline for all three cores: crate tests, JS vector drift, extraction drift, Lean proofs + axioms. |
| `verification/install-toolchain.sh` | Download the pinned Aeneas tarball (bundles matching Charon; Linux x86_64). |
| `.github/workflows/lean-verification.yml` | Independent path-filtered CI workflow (separate from `pr-checks.yml`); triggers on the verified/Lean/verification paths, `Cargo.toml`, `Cargo.lock` and selected runtime call sites of the verified cores (`l2-c4-rules-core`, `l2-stat-core`, `l2-matchup-core`, `l2-hot-combat-core`, `l2-cold-world-core/src/{hit_rules,rewards}.rs`, `l2-persist-core/src/{codec,cow_store}.rs`, `l2-server/src/{persistence.rs,game_server/{progression,enchant,packets,shop,stat_sources}.rs}`). |
| `.github/workflows/c4-verification.yml` | Separate path-filtered workflow for the C4 reference model: `c4-spec` job (spec build, no-sorry/axiom audit, oracle-vector and citation drift; no Aeneas/Mathlib) and `c4-refinement` job (Aeneas bridge build + axiom audit). |

## Reproduce

### A. Light checks (no Aeneas/Lean toolchain, same as normal Cargo)

```bash
cargo test -p l2-progression-verified -p l2-c4-rules-verified -p l2-economy-verified --locked
```

This runs the progression unit tests, the C4 table invariants, the property sweep over caps
1..=78 and the 20,471-row JS parity matrix, plus the C4-rule and economy/enchant conservation
unit tests (and the enchant-equivalence regression test). It requires no verification toolchain
and is what `cargo test --workspace` runs. `verification/gen-js-vectors.mjs --check` additionally verifies the
committed vectors against the pinned JS reference (needs Node 22 and a full git clone with
`b7df731ac`; it skips regeneration in the light Cargo test path).

### B. Full pipeline

```bash
# One-time: install pinned Charon/Aeneas (Linux x86_64) and Rust nightly for Charon.
bash verification/install-toolchain.sh
rustup toolchain install nightly-2026-11-25 --profile minimal \
  --component rustc-dev,llvm-tools,rust-src

# One-shot: crate tests, JS vector drift, extraction drift, Lean proofs, axiom audit.
bash verification/verify.sh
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
| `SKIP_JS=1` | skip the optional JS vector regeneration check |

### C. Individual stages

```bash
# Re-extract a Lean model from the Rust crate and overwrite the checked-in file.
bash verification/extract-lean.sh c4-rules          # or progression / economy
# Drift check only: fail if checked-in Lean differs from a fresh Aeneas extraction.
bash verification/extract-lean.sh c4-rules --check
# Lean proofs + no-sorry/admit scan + #print axioms audit (progression, c4-rules, economy, or all).
bash verification/check-proofs.sh all
# Regenerate or check the JS parity vectors (Node 22, pinned commit b7df731ac).
node verification/gen-js-vectors.mjs
node verification/gen-js-vectors.mjs --check
# Reproduce the f64 gap-factor rational/fixed-point discrepancy counts.
node verification/f64-parity-probe.mjs
```

Extraction is deterministic: re-running Charon + Aeneas on the current crate source reproduces the
checked-in Lean model (`L2ProgressionVerified.lean`, `L2C4RulesVerified.lean`,
`L2EconomyVerified.lean`) byte-for-byte. The generated files contain only repository-relative
source comments (for example `crates/l2-c4-rules-verified/src/lib.rs`) and no local paths;
`extract-lean.sh` fails if absolute local paths appear.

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

`crates/l2-c4-spec-lean` is a hand-written Lean 4.36 specification of the C4 progression and
reward rules that does **not** depend on Aeneas or Mathlib. It models exact integers/rationals and
proves 217 properties of those models (`C4Spec/Progression.lean`, `Rewards.lean`, `Party.lean`,
`DeathPenalty.lean`, `Resurrect.lean`, `Quest.lean`): award conservation and clamping, level
resolution/monotonicity, gap-factor bounds/antitonicity, overhit bounds, party bonus/cutoff/share
invariants, death-loss brackets/rounding/interval and no-penalty predicates, resurrection bounds,
and quest reward scaling laws. `crates/l2-c4-refinement-lean` bridges the generated Lean models to
`C4Spec` and proves 9 refinement theorems for the discrete progression and death-penalty rules.

Runtime `f64` behavior (base EXP multiplication, `powf` gap factor, overhit/party/quest/resurrection
rounding, WIT stat lookup) is deliberately classified **tested-only** and pinned by independent
oracle vectors in `verification/c4/oracle-vectors/`, generated from public C4 references and the
pre-cutover JS reference (never from Rust). Reference divergences and fixed player-core gaps are
recorded in [`verification/c4/gap-report.md`](c4/gap-report.md) and
[`verification/c4/rule-registry.json`](c4/rule-registry.json).

```bash
# C4 spec build + no-sorry scan + 217-theorem axiom audit (no Aeneas needed)
bash verification/check-proofs.sh c4-spec
# Aeneas bridge build + 9-theorem axiom audit
bash verification/check-proofs.sh c4-refinement
# Oracle vectors / hash drift and public citation/confidentiality check
node verification/c4/gen-oracle-vectors.mjs --check
python3 verification/c4/check-citations.py --check
```

`verification/check-proofs.sh all` still covers only the three original Aeneas-verified cores;
`verification/check-proofs.sh c4` runs both C4 targets. The C4 model is checked by its own
path-filtered workflow `.github/workflows/c4-verification.yml` and is not a Cargo dependency.

## CI

`.github/workflows/lean-verification.yml` is an independent, path-filtered workflow and is not part
of `pr-checks.yml`. It triggers on the verified/Lean/verification paths, `Cargo.toml`,
`Cargo.lock` and the runtime call sites listed in the layout table. It has two jobs:

1. `progression-core` (light, <1 min): Cargo tests for all three verified crates, JS parity vector
   drift, static sorry/admit scan across all three Lean crates.
2. `lean-proofs` (heavy): installs the pinned Aeneas tarball (bundled matching Charon; ~160 MB
   download) and Lean 4.36.0 via elan, installs Rust `nightly-2026-11-25` with `rustc-dev`,
   `llvm-tools` and `rust-src`, then runs `verification/verify.sh` (extraction drift for all three
   cores + proofs + axiom audits).

`lean-proofs` requires **network access** (GitHub release tarball, elan/Lean toolchain, Rust
nightly components, and Lake fetching the Aeneas mathlib v4.36.0 dependency/cache) and roughly
**10-12 GB of free disk** for the toolchain plus unpacked Lake packages (~7.3 GB mathlib cache). A
cold run on a GitHub-hosted runner measured ~5 minutes for the job (the mathlib cache decompresses
in under a minute); the job timeout is 60 minutes. If the team wants PR CI to stay light, this job
can be gated to `workflow_dispatch`/label without affecting the crate tests or the light job.

Normal `cargo build`/`cargo test` never depends on Charon, Aeneas or Lean.

## Limitations

See [`COVERAGE.md`](COVERAGE.md) for the full proven / tested-only / out-of-scope matrix for all
three cores, the exact Aeneas f64 blocker and the empirical evidence used to keep the base-EXP and
gap-factor formulas in `f64` rather than replacing them with an integer approximation.

## Reference semantics note

The authoritative pre-cutover JS reference is the commit immediately before the native cutover
(`2dc729593^`, also present at `b7df731ac`); the older snapshot `559c85a0b` predates several C4
rule fixes. The death EXP loss brackets (`l2-c4-rules-verified::death_exp_loss_bps`) follow the latest
reference, where the JS `DeathExperience` module delegates to `C4RulesNative.deathExpLossBps`
(10% / 7% / 4% by level bracket, quartered in clan war/festival) rather than the older linear
`6.5 - 0.07 * level` taper. See `COVERAGE.md` §6 for the exact Lean model of these brackets and the
interval/rounding helper (`death_exp_loss`).
