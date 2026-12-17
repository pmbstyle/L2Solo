import C4Spec.Rewards

/-! # Chronicle 4 EXP/EXPSP multiplier application specification

Clean-room model of the `expMul` effect multiplier (Expertise grade penalty and
EXP-rate buffs) in the C4 reward pipeline. Internal provisional canonical
(DEC-19; four-build cross-check): the EXP/EXPSP multiplier applies to BOTH EXP
and SP (the four builds apply `[event] exprate` to EXP and SP alike; public C4
emulators apply `Stat.EXPSP_RATE` to both):

* kill EXP: `max(0, round(shareExp * expRate * expMul))`;
* kill SP: `max(0, round(shareSp * spRate * expMul))`;
* quest EXP: `max(0, round((stepExp * questExpRate) * expMul))`;
* quest SP: `max(0, round((stepSp * questSpRate) * expMul))`.

`spRate` remains the separate L2Solo SP-rate parameter; in C4 the shared event
exprate feeds both EXP and SP. The frozen L2Solo runtime applies `expMul` to EXP
only and is a recorded parity divergence (clean-core follow-up, TON14/L2Solo#295 /
#383). Runtime `f64` products/rounding and the Expertise grade-penalty data
(0.22 when the equipped rank exceeds Expertise) are pinned by oracle vectors
and tested-only; exact-rational identities are proved here. -/

namespace C4Spec.ExpMul

open C4Spec.Rewards

/-- Kill EXP grant: `max(0, round(share * expRate * expMul))`. -/
def killExp (shareExp : Nat) (expRate expMul : Rat) : Nat :=
  roundHalfUpClamped ((shareExp : Rat) * expRate * expMul)

/-- Kill SP grant: `max(0, round(shareSp * spRate * expMul))`; the EXP/EXPSP
multiplier applies to SP too (canonical EXP+SP), while overhit never does. -/
def killSp (shareSp : Nat) (spRate expMul : Rat) : Nat :=
  roundHalfUpClamped ((shareSp : Rat) * spRate * expMul)

/-- Quest EXP grant: `max(0, round((stepExp * questExpRate) * expMul))`. -/
def questExp (stepExp : Nat) (questExpRate expMul : Rat) : Nat :=
  roundHalfUpClamped (((stepExp : Rat) * questExpRate) * expMul)

/-- Quest SP grant: `max(0, round((stepSp * questSpRate) * expMul))`; the
EXP/EXPSP multiplier applies to SP too. -/
def questSp (stepSp : Nat) (questSpRate expMul : Rat) : Nat :=
  roundHalfUpClamped (((stepSp : Rat) * questSpRate) * expMul)

/-- One member's kill grant pair `(exp, sp)`. -/
def killPipeline (shareExp shareSp : Nat) (expRate spRate expMul : Rat) : Nat × Nat :=
  (killExp shareExp expRate expMul, killSp shareSp spRate expMul)

/-- One quest step's grant pair `(exp, sp)`. -/
def questPipeline (stepExp stepSp : Nat) (questExpRate questSpRate expMul : Rat) : Nat × Nat :=
  (questExp stepExp questExpRate expMul, questSp stepSp questSpRate expMul)

end C4Spec.ExpMul
