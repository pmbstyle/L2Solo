import C4Spec.Rewards
import C4Spec.Party

/-! # Chronicle 4 EXP/EXPSP multiplier application specification

Clean-room model of the `expMul` effect multiplier (Expertise grade penalty and
EXP-rate buffs) in the C4 reward pipeline. Internal provisional canonical
(DEC-19; four-build cross-check): the EXP/EXPSP multiplier applies to BOTH EXP
and SP (the four builds apply `[event] exprate` to EXP and SP alike; public C4
emulators apply `Stat.EXPSP_RATE` to both):

* kill EXP: `max(0, round(shareExp * expRate * expMul))`;
* kill SP: `max(0, round(shareSp * spRate * expMul))`;
* quest EXP: `max(0, round((stepExp * questExpRate) * expMul))`;
* quest SP: `max(0, round((stepSp * questSpRate) * expMul))`;
* pet fixed split owner/pet EXP and SP: each side takes `expRate`/`spRate` and
  the shared `expMul`, with integer truncation toward zero (`max 0 ⌊x⌋`) as in
  the four-build split (the four builds apply `[event] exprate` to owner and
  pet EXP/SP alike and cast the positive product to int); kill/quest keep the
  round-half-up convention above.

`spRate` remains the separate L2Solo SP-rate parameter; in C4 the shared event
exprate feeds both EXP and SP. The frozen L2Solo runtime applies `expMul` to EXP
only (including the pet pipeline) and is a recorded parity divergence
(clean-core follow-up, TON14/L2Solo#295/#322/#383/#387). Runtime `f64` products/rounding and the Expertise grade-penalty data
(0.22 when the equipped rank exceeds Expertise) are pinned by oracle vectors
and tested-only; exact-rational identities are proved here. -/

namespace C4Spec.ExpMul

open C4Spec.Rewards
open C4Spec.Party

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

/-! ### Pet fixed-split awards

For `get_exp_type >= 0` the C4 pet split gives the owner `get_exp_type/100` and
the pet the remainder. Both sides take the per-pipeline rate and the shared
EXP/EXPSP `expMul` on EXP and SP; the four builds apply the event exprate to
owner and pet EXP and SP alike and cast the positive product to int, so the
pet fixed split truncates (`max 0 ⌊x⌋`) while kill/quest use round-half-up. -/

/-- Truncation toward zero clamped at 0 (`max 0 ⌊x⌋`), used by the C4 pet
fixed split. -/
def petTrunc (x : Rat) : Nat := truncRat x

/-- Pet fixed-split owner EXP: `max(0, trunc(exp * ownerShare * expRate * expMul))`. -/
def petOwnerExp (exp : Nat) (ownerShare expRate expMul : Rat) : Nat :=
  petTrunc ((exp : Rat) * ownerShare * expRate * expMul)

/-- Pet fixed-split owner SP: `max(0, trunc(sp * ownerShare * spRate * expMul))`. -/
def petOwnerSp (sp : Nat) (ownerShare spRate expMul : Rat) : Nat :=
  petTrunc ((sp : Rat) * ownerShare * spRate * expMul)

/-- Pet fixed-split pet-side EXP: `max(0, trunc(exp * petShare * expRate * expMul))`. -/
def petShareExp (exp : Nat) (petShare expRate expMul : Rat) : Nat :=
  petTrunc ((exp : Rat) * petShare * expRate * expMul)

/-- Pet fixed-split pet-side SP: `max(0, trunc(sp * petShare * spRate * expMul))`. -/
def petShareSp (sp : Nat) (petShare spRate expMul : Rat) : Nat :=
  petTrunc ((sp : Rat) * petShare * spRate * expMul)

/-- One fixed-split owner award pair `(exp, sp)`. -/
def petOwnerAward (exp sp : Nat) (ownerShare expRate spRate expMul : Rat) : Nat × Nat :=
  (petOwnerExp exp ownerShare expRate expMul, petOwnerSp sp ownerShare spRate expMul)

/-- One fixed-split pet-side award pair `(exp, sp)`. -/
def petShareAward (exp sp : Nat) (petShare expRate spRate expMul : Rat) : Nat × Nat :=
  (petShareExp exp petShare expRate expMul, petShareSp sp petShare spRate expMul)

end C4Spec.ExpMul
