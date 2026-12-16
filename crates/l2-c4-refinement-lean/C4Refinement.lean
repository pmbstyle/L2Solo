import C4Spec
import ProgressionLean.L2ProgressionVerified
import C4Lean.L2C4RulesVerified
import EconomyLean.L2EconomyVerified
import C4Refinement.Progression
import C4Refinement.DeathPenalty

/-! # C4 implementation/refinement bridge

This library connects the clean-room `C4Spec` specification to the generated Lean
models that back the runtime rules:

* `ProgressionLean.L2ProgressionVerified` (effective level cap, level clamp,
  maximum allowed experience, award accounting, level resolution);
* `C4Lean.L2C4RulesVerified` (death EXP loss brackets and exact interval
  rounding);
* `EconomyLean.L2EconomyVerified` (imported here for the shared kernel/toolchain
  check; the extracted economy rules are outside this C4 specification batch,
  and the clean-room `C4Spec/Economy.lean` castle tax/treasury model has no
  Aeneas refinement theorem yet).

Proven refinement theorems: `effective_level_cap_refines`, `clamp_level_wp`,
`clamp_level_refines`, `maximum_allowed_experience_refines`,
`apply_exp_award_refines`, `level_for_experience_refines`,
`death_exp_loss_bps_refines`, `death_exp_loss_refines`.

Remaining bridge scope: the reward/party/quest/resurrect specifications are
floating-point or runtime-pipeline rules with no Aeneas-extracted Lean model in
these crates (`f64` `powf`/rounding and WIT base-stat lookup are outside the
Aeneas subset), so they are characterized by the spec and exercised by oracle
vectors rather than by an impl-vs-spec Lean theorem. No placeholder proofs and no
non-standard axioms are used. -/
