# EXP / level progression verification (Aeneas + Lean 4)

Reproducible formal-verification pipeline for the pure integer C4 EXP-progression core in
`crates/l2-progression-verified`. The Lean 4 model is extracted from the real Rust crate by
Charon + Aeneas (it is not a hand-written copy), and every public function has machine-checked
Lean theorems with no `sorry`, no `admit` and no non-standard axioms.

The merged player-kill EXP reward path (`crates/l2-server/src/game_server/progression.rs`) calls
this crate directly, so the verified core is the single source of truth for cap/award/level there.
Quest rewards, cold-bot progression and admin set-level are follow-ups and do not call the verified
core yet. See "Runtime integration" below and the coverage report in [`COVERAGE.md`](COVERAGE.md).

## Pinned toolchain

| Tool | Version | Notes |
|---|---|---|
| Charon | 0.1.338 (`3f69bd9f4c823f77943875ae377a43b7e2c3117a`) | bundled in the Aeneas tarball; matches Aeneas `charon-pin` |
| Aeneas | `nightly-2026.12.11-0a8562f` | Lean backend bundled in `backends/lean` |
| Rust for Charon | `nightly-2026-11-25` | from Charon `rust-toolchain` (needs `rustc-dev`, `llvm-tools`, `rust-src`) |
| Lean 4 / Lake | 4.36.0 (commit `611c117`) / Lake 5.0.0 | `crates/l2-progression-lean/lean-toolchain` = `leanprover/lean4:v4.36.0` |
| Cargo / rustc (crate build) | 1.100.1 / 1.100.1 (`2026-11-25`) | stable toolchain; verified crate has zero dependencies |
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
| `verification/extract-progression.sh` | Re-extract Rust -> Lean through Charon + Aeneas (`--check` = drift check). |
| `verification/check-proofs.sh` | Lean build, static `sorry`/`admit` scan, `#print axioms` audit. |
| `verification/gen-js-vectors.mjs` | Regenerate/check JS parity vectors from commit `b7df731ac`. |
| `verification/f64-parity-probe.mjs` | Reproducible probe for the f64 gap-factor rational/fixed-point discrepancy (why f64 stays runtime-tested-only). |
| `verification/verify.sh` | One-shot pipeline: crate tests, JS vector drift, extraction drift, Lean proofs + axioms. |
| `verification/install-toolchain.sh` | Download the pinned Aeneas tarball (bundles matching Charon; Linux x86_64). |
| `.github/workflows/lean-verification.yml` | Independent path-filtered CI workflow (separate from `pr-checks.yml`); triggers on the crate/Lean/verification paths plus `Cargo.toml`, `Cargo.lock` and `crates/l2-server/src/game_server/progression.rs`. |

## Reproduce

### A. Light checks (no Aeneas/Lean toolchain, same as normal Cargo)

```bash
cargo test -p l2-progression-verified --locked
```

This runs the 5 unit tests, the C4 table invariants, the property sweep over caps 1..=78 and the
20,471-row JS parity matrix. It requires no verification toolchain and is what
`cargo test --workspace` runs. `verification/gen-js-vectors.mjs --check` additionally verifies the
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
# Re-extract the Lean model from the Rust crate and overwrite the checked-in file.
bash verification/extract-progression.sh
# Drift check only: fail if checked-in Lean differs from a fresh Aeneas extraction.
bash verification/extract-progression.sh --check
# Lean proofs + no-sorry/admit scan + #print axioms audit.
bash verification/check-proofs.sh
# Regenerate or check the JS parity vectors (Node 22, pinned commit b7df731ac).
node verification/gen-js-vectors.mjs
node verification/gen-js-vectors.mjs --check
# Reproduce the f64 gap-factor rational/fixed-point discrepancy counts.
node verification/f64-parity-probe.mjs
```

Extraction is deterministic: re-running Charon + Aeneas on the current crate source reproduces the
checked-in `L2ProgressionVerified.lean` byte-for-byte. The generated file contains only repository-
relative source comments (for example `crates/l2-progression-verified/src/lib.rs`) and no local
paths; `extract-progression.sh` fails if absolute local paths appear.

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

## Runtime integration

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

The native player-kill EXP/SP grant in `crates/l2-server` now calls these helpers
(`crates/l2-server/src/game_server/progression.rs`, merged in `pmbstyle/L2Solo#419` / commit
`67f4cf07f`), with `content_cap = maxLevel` until a `Progression.contentCap` config field is added;
the **player-kill path only** therefore uses this crate as its single source of truth for
cap/award/level. Other runtime paths that still duplicate the level-up loop (`persistence.rs` quest
commit, `living_world.rs` cold-bot progression, admin set-level) are follow-ups and do not call the
verified core yet. Base EXP, the level-gap factor, rate multipliers and rounding stay `f64` in the
runtime and are covered by the JS parity / regression suites, not by this proof; see
[`COVERAGE.md`](COVERAGE.md).

## CI

`.github/workflows/lean-verification.yml` is an independent, path-filtered workflow and is not part
of `pr-checks.yml`. It triggers on the crate/Lean/verification paths, `Cargo.toml`, `Cargo.lock`
and `crates/l2-server/src/game_server/progression.rs`. It has two jobs:

1. `progression-core` (light, <1 min): Cargo tests for the crate, JS parity vector drift, static
   sorry scan.
2. `lean-proofs` (heavy): installs the pinned Aeneas tarball (bundled matching Charon; ~160 MB
   download) and Lean 4.36.0 via elan, installs Rust `nightly-2026-11-25` with `rustc-dev`,
   `llvm-tools` and `rust-src`, then runs `verification/verify.sh` (extraction drift + proofs +
   axiom audit).

`lean-proofs` requires **network access** (GitHub release tarball, elan/Lean toolchain, Rust
nightly components, and Lake fetching the Aeneas mathlib v4.36.0 dependency/cache) and roughly
**10-12 GB of free disk** for the toolchain plus unpacked Lake packages (~7.3 GB mathlib cache). A
cold run on a GitHub-hosted runner measured ~5 minutes for the job (the mathlib cache decompresses
in under a minute); the job timeout is 60 minutes. If the team wants PR CI to stay light, this job
can be gated to `workflow_dispatch`/label without affecting the crate tests or the light job.

Normal `cargo build`/`cargo test` never depends on Charon, Aeneas or Lean.

## Limitations

See [`COVERAGE.md`](COVERAGE.md) for the full proven / tested-only / out-of-scope matrix, the exact
Aeneas f64 blocker and the empirical evidence used to keep the base-EXP and gap-factor formulas in
`f64` rather than replacing them with an integer approximation.
