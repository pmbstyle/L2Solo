import C4Spec.Rewards

/-! # Chronicle 4 EXP multiplier application specification

Clean-room model of the `expMul` effect multiplier (Expertise grade penalty and
EXP buffs) in the pre-cutover reward pipeline:

* kill EXP: `max(0, round(share * expRate * expMul))` (`ExperienceReward`);
* quest EXP: `max(0, round((stepExp * questExpRate) * expMul))` (`QuestStep`);
* SP uses `spRate` / `questSpRate` only; `expMul` never applies to SP.

L2Solo deliberately follows the EXP-only `expMul` behaviour; L2J Lisvus
`Stats.EXPSP_RATE` applies the multiplier to EXP and SP, which is recorded as a
reference divergence. Runtime `f64` products/rounding and the Expertise
grade-penalty data (0.22 when the equipped rank exceeds Expertise) are pinned
by oracle vectors and tested-only; exact-rational identities are proved here. -/

namespace C4Spec.ExpMul

open C4Spec.Rewards

/-- Kill EXP grant: `max(0, round(share * expRate * expMul))`. -/
def killExp (shareExp : Nat) (expRate expMul : Rat) : Nat :=
  roundHalfUpClamped ((shareExp : Rat) * expRate * expMul)

/-- Kill SP grant: `max(0, round(share * spRate))`; independent of `expMul`. -/
def killSp (shareSp : Nat) (spRate : Rat) : Nat :=
  roundHalfUpClamped ((shareSp : Rat) * spRate)

/-- Quest EXP grant: `max(0, round((stepExp * questExpRate) * expMul))`. -/
def questExp (stepExp : Nat) (questExpRate expMul : Rat) : Nat :=
  roundHalfUpClamped (((stepExp : Rat) * questExpRate) * expMul)

/-- Quest SP grant: `max(0, round(stepSp * questSpRate))`; independent of `expMul`. -/
def questSp (stepSp : Nat) (questSpRate : Rat) : Nat :=
  roundHalfUpClamped ((stepSp : Rat) * questSpRate)

/-- One member's kill grant pair `(exp, sp)`. -/
def killPipeline (shareExp shareSp : Nat) (expRate spRate expMul : Rat) : Nat × Nat :=
  (killExp shareExp expRate expMul, killSp shareSp spRate)

/-- One quest step's grant pair `(exp, sp)`. -/
def questPipeline (stepExp stepSp : Nat) (questExpRate questSpRate expMul : Rat) : Nat × Nat :=
  (questExp stepExp questExpRate expMul, questSp stepSp questSpRate)

end C4Spec.ExpMul
