import Aeneas
import C4Spec
import EconomyLean.L2EconomyVerified
import EconomyLean.Proofs

open Aeneas Aeneas.Std Result

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Refinement.Siege

/-! ## Siege mass-teleporter delay Impl=Spec bridge

Refines the extracted `l2_economy_verified.siege_mass_teleporter_delay_ms` to
`C4Spec.Siege.massTeleporterDelay`: 30 s while any Life Control Tower lives and
480 s when all are destroyed. The delay arithmetic is the whole pure kernel;
tower-liveness state and the mass-teleport caller remain runtime-tested. -/

theorem siege_mass_teleporter_delay_refines (all_life_towers_dead : Bool) :
    ∀ r, l2_economy_verified.siege_mass_teleporter_delay_ms all_life_towers_dead = ok r →
      r.val = C4Spec.Siege.massTeleporterDelay all_life_towers_dead := by
  intro r hr
  unfold l2_economy_verified.siege_mass_teleporter_delay_ms at hr
  unfold C4Spec.Siege.massTeleporterDelay
  cases all_life_towers_dead with
  | true =>
      unfold l2_economy_verified.SIEGE_MASS_DELAY_NO_TOWERS_MS at hr
      simp at hr; subst r; decide
  | false =>
      unfold l2_economy_verified.SIEGE_MASS_DELAY_NORMAL_MS at hr
      simp at hr; subst r; decide

end C4Refinement.Siege
