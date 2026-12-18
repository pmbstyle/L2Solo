# Formal Verification Projects (`formal/`)

All non-Cargo Lean 4 projects live here, separated from the Rust workspace in
[`crates/`](../crates/README.md):

| Directory | Role | Toolchain | CI Workflow |
|---|---|---|---|
| [`c4-spec/`](c4-spec) | Clean-room hand-written C4 reference specification (`C4Spec`) | Lean 4.36.0 (no Aeneas, no Mathlib) | `c4-verification.yml` |
| [`c4-refinement/`](c4-refinement) | Aeneas refinement bridge connecting `C4Spec` to the extracted models (`C4Refinement`) | Lean 4.36.0 + Aeneas | `c4-verification.yml` |
| [`aeneas/`](aeneas) | 8 Rust-to-Lean models extracted via Charon + Aeneas (`c4-rules`, `combat`, `economy`, `geodata`, `planner`, `progression`, `stat`, `wish`) | Lean 4.36.0 + Aeneas + Charon | `lean-verification.yml` |

The corresponding Rust `l2-*-verified` crates remain in `crates/` because they
are real Cargo workspace members built and tested by `cargo test --workspace`.

See [`verification/README.md`](../verification/README.md) for verification
commands and [`verification/COVERAGE.md`](../verification/COVERAGE.md) for
proof-coverage details.
