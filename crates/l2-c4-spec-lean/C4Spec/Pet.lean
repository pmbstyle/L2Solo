import C4Spec.Rewards

/-! # Chronicle 4 pet and servitor reward specification

Clean-room exact-rational/Nat model of the C4 pet owner-share and death
formulas from the four-build cross-check (pet attribute `get_exp_type` (owner-retained EXP/SP share), reward
distribution and pet death) plus pre-cutover `PetRules.js`/`PetRuntime.js`
policy details:

* C4 `get_exp_type` is the owner-retained EXP/SP percentage by npc id and
  level: Sin Eater 12564 -> 0; baby pets 12780/12782/12781 -> 70 at levels
  1-19 and 90 at levels 20-81; normal pets/hatchlings/striders/wyvern carry
  the -1 sentinel (no fixed share);
* fixed split (owner-retained `get_exp_type` >= 0): owner = trunc(ownerShare *
  pool * expRate), pet = trunc(petShare * pool * expRate) with EXP and SP
  separately; the shared EXP/EXPSP `expMul` applies to both EXP and SP on the
  owner and pet side (C4Spec.ExpMul.petOwnerAward/petShareAward; vectors pin
  the truncation ordering), while the frozen pre-cutover runtime keeps
  EXP-only expMul as a recorded parity divergence (D-07/DEC-19; #322/#387);
  the pet -1 sentinel has
  no fixed share: solo keeps 100% on the owner, the party path splits the
  member share by `1 - min(1, petDamage / (partyDamage / memberCount))`;
* no owner/pet range check and no alive check in the split; the owner's
  effective pet share uses `petPresent` (no pet -> owner keeps all);
* pet death loss (four-build cross-check): `trunc((exp(level+1) - exp(level))
  * max(4, 10 - 0.125*(level-1))/100 * 2.0)` (negative, truncation toward
  zero); peace/town zone -> 0; enemy/war or PvP/war flag -> `trunc(loss/4)`
  unless a safe geo cell -> 0; otherwise full loss (no PvP/Siege emulator
  exemption);
* pet revive: `round(lostExp * clamp(recovery, 0, 100) / 100)` (C4 2179
  effect param 200 clamps to 100% effective like data power 100);
* pet damage shares, level penalty (`diff > 5 -> 1 - diff/10`, `diff > 8 ->
  0`), pet award caps and the damage-share reward pipeline remain documented
  L2Solo policy (DEC-7); the native server has no hot pet/summon reward
  domain yet (issue #322), so these formulas are pure reference models pinned
  by oracle vectors. -/

namespace C4Spec.Pet

open C4Spec.Rewards

/-- `PetRules.POLICY.maxLevel`. -/
def maxLevel : Nat := 80

/-- `PetRules.POLICY.corpseMs`: 20 minutes. -/
def corpseMs : Nat := 1200000

/-- `PetRules.POLICY.rewardRadius`: 2-D pet reward radius (L2Solo policy). -/
def rewardRadius : Rat := 2500

/-! ## C4 owner-retained `get_exp_type` table -/

/-- C4 pet attribute data `get_exp_type` (owner-retained EXP/SP share in percent) by
pet npc id and level. `none` represents the -1 sentinel used by normal
pets/hatchlings/striders/wyvern. -/
def getExpTypePct (npcId level : Nat) : Option Nat :=
  if npcId = 12564 then some 0
  else if npcId = 12780 ∨ npcId = 12782 ∨ npcId = 12781 then
    some (if level ≤ 19 then 70 else 90)
  else none

/-- Owner-retained fraction for the fixed per-pet split. For the -1 sentinel
the solo path keeps 100% on the owner. -/
def ownerSharePct (npcId level : Nat) : Rat :=
  match getExpTypePct npcId level with
  | some p => (p : Rat) / 100
  | none => 1

/-- Pet share fraction for the fixed per-pet split (`100 - get_exp_type`
percent when get_exp_type >= 0; 0 for the -1 sentinel solo path). -/
def petSharePct (npcId level : Nat) : Rat := 1 - ownerSharePct npcId level

/-- Party path owner share: `get_exp_type/100` when >= 0; for the -1 sentinel
`1 - min(1, petDamage / (partyDamage / memberCount))`. -/
def partyOwnerShare (getExpType : Option Nat) (petDamage avgMemberDamage : Rat) : Rat :=
  match getExpType with
  | some p => (p : Rat) / 100
  | none => if avgMemberDamage ≤ 0 then 1 else
      1 - (if 1 ≤ petDamage / avgMemberDamage then 1 else petDamage / avgMemberDamage)

/-- Pet base EXP from a pet-taken share: `exp * petShare`. -/
def petOwnerAwardExpBase (exp : Nat) (petShare : Rat) : Rat :=
  (exp : Rat) * petShare

/-- Pet base SP from a pet-taken share: `sp * petShare`. -/
def petOwnerAwardSpBase (sp : Nat) (petShare : Rat) : Rat :=
  (sp : Rat) * petShare

/-- Owner base EXP after the owner share and servitor EXP penalty
(`NpcDied`: `exp * ownerShare * (1 - servitorPenalty)`). -/
def ownerAwardExpBase (exp : Nat) (ownerShare servitorPenalty : Rat) : Rat :=
  (exp : Rat) * ownerShare * (1 - servitorPenalty)

/-- Owner base SP after the owner share (`NpcDied`: `sp * ownerShare`). -/
def ownerAwardSpBase (sp : Nat) (ownerShare : Rat) : Rat :=
  (sp : Rat) * ownerShare

/-- `PetRuntime.recordDamage` effective damage clamp: `max(0, min(damage, npcHp))`. -/
def effectivePetDamage (damage npcHp : Rat) : Rat :=
  if damage ≤ npcHp then (if 0 ≤ damage then damage else 0)
  else (if 0 ≤ npcHp then npcHp else 0)

/-- One `PetRuntime.rewardDamage` share step: `min(1 - used, damage / npcMaxHp)`. -/
def damageShare (used damage npcMaxHp : Rat) : Rat :=
  if 1 - used ≤ damage / npcMaxHp then 1 - used else damage / npcMaxHp

/-- `(newUsed, share)` for one pet damage entry; `newUsed = used + share`. -/
def damageShareStep (used damage npcMaxHp : Rat) : Rat × Rat :=
  let share := damageShare used damage npcMaxHp
  (used + share, share)

/-- `rewardDamage` return value: `max(0, 1 - used)`. -/
def remainingShare (used : Rat) : Rat :=
  if 1 - used ≤ 0 then 0 else 1 - used

/-- Pet damage-share level penalty (`PetRules.levelPenalty`, L2Solo policy). -/
def levelPenalty (petLevel mobLevel : Nat) : Rat :=
  if petLevel > mobLevel + 8 then 0
  else if petLevel > mobLevel + 5 then
    1 - ((petLevel - mobLevel : Nat) : Rat) / 10
  else 1

/-- Doubled linear-taper death penalty in basis points of the level EXP span:
`2 * max(4, 10 - 0.125*(level-1))` percent -> `max(800, 2000 - 25*(level-1))`
hundredths of a percent. -/
def doubledDeathPercentBps (level : Nat) : Nat :=
  if level = 0 then 2000 else max 800 (2000 - 25 * (level - 1))

/-- C4 pet death EXP loss: trunc toward zero of `(delta * max(4, 10 - 0.125*
(level-1))/100) * 2.0`; for non-negative spans this equals
`(delta * doubledDeathPercentBps level) / 10000`. -/
def deathLoss (level delta : Nat) : Nat :=
  (delta * doubledDeathPercentBps level) / 10000

/-- Quartered pet death loss (`trunc(loss/4)` on enemy/war or PvP/war flag). -/
def deathLossQuartered (level delta : Nat) : Nat := deathLoss level delta / 4

/-- Zone-aware pet death loss: peace/town zone -> 0; PvP/war flag -> quartered
unless safe geo cell -> 0; otherwise full base loss. -/
def deathLossForZone (level delta : Nat) (peaceZone pvpFlag safeCell : Bool) : Nat :=
  if peaceZone then 0
  else if pvpFlag then (if safeCell then 0 else deathLossQuartered level delta)
  else deathLoss level delta

/-- JS pet death EXP after the loss: `exp - min(exp, loss)` = `max(0, exp - lost)`. -/
def expAfterDeathLoss (exp lost : Nat) : Nat :=
  exp - min exp lost

/-- Pet revive restore: `round(lostExp * clamp(recovery, 0, 100) / 100)`.
    A C4 2179 effect param of 200 clamps to 100% (full restore). -/
def reviveRestored (lostExp : Nat) (recovery : Rat) : Nat :=
  roundHalfUpClamped
    ((lostExp : Rat) * (if recovery < 0 then 0 else if 100 < recovery then 100 else recovery) / 100)

/-- Pet EXP award: `min(maxExp - 1, exp + max(0, round(exp * expRate)))`. -/
def petAwardExp (exp : Nat) (expRate : Rat) (maxExpMinusOne : Nat) : Nat :=
  min maxExpMinusOne (exp + roundHalfUpClamped ((exp : Rat) * expRate))

/-- Pet SP award: `min(2147483647, sp + max(0, round(sp * spRate)))`. -/
def petAwardSp (sp : Nat) (spRate : Rat) : Nat :=
  min 2147483647 (sp + roundHalfUpClamped ((sp : Rat) * spRate))

/-- Party base EXP after pet damage shares: `adjustedExp * remainingShare`. -/
def partyBaseExp (adjustedExp remaining : Rat) : Rat := adjustedExp * remaining

/-- Party base SP after pet damage shares: `baseSp * remainingShare`. -/
def partyBaseSp (baseSp remaining : Rat) : Rat := baseSp * remaining

/-- Pet reward pipeline composition: gap-adjusted/overhit-adjusted base EXP is
scaled by the pet damage remaining share and then by the owner's
`ownerShare * (1 - servitorPenalty)` factor. -/
def petRewardPipelineOwnerBase (adjustedExp remaining ownerShare servitorPenalty : Rat) : Rat :=
  partyBaseExp adjustedExp remaining * ownerShare * (1 - servitorPenalty)

/-- Pet side of the same pipeline: `base * remaining * petShare`. -/
def petRewardPipelinePetBase (adjustedExp remaining petShare : Rat) : Rat :=
  partyBaseExp adjustedExp remaining * petShare

/-- Gain added by one pet EXP award before capping: `max(0, round(exp * expRate))`. -/
def petAwardExpGain (exp : Nat) (expRate : Rat) : Nat :=
  roundHalfUpClamped ((exp : Rat) * expRate)

/-! ## Goal v13 pet reward eligibility default -/

/-- Pet reward eligibility state: current pet, alive, not evolving, not
expired and owner not mounted. -/
structure PetRewardState where
  isCurrentPet : Bool
  alive : Bool
  evolving : Bool
  expired : Bool
  ownerMounted : Bool

/-- Final eligibility default for pet rewards: all five conditions hold. An
ineligible pet receives no award; a fixed split keeps the owner-retained share
and the -1 party path treats the pet as absent. -/
def petRewardEligible (s : PetRewardState) : Prop :=
  s.isCurrentPet = true ∧ s.alive = true ∧ s.evolving = false ∧
    s.expired = false ∧ s.ownerMounted = false

/-- Pet award gated by eligibility: ineligible pets receive zero. -/
def petAwardIfEligible (eligible : Bool) (petBase : Rat) : Rat :=
  if eligible then petBase else 0

/-- Fixed-split owner award is independent of pet eligibility: an ineligible
pet forfeits only its own share, never the owner-retained share. -/
def fixedSplitOwnerAward (exp : Nat) (ownerShare servitorPenalty : Rat)
    (_eligible : Bool) : Rat :=
  ownerAwardExpBase exp ownerShare servitorPenalty

end C4Spec.Pet
