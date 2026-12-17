import C4Spec.Rewards

/-! # Chronicle 4 pet and servitor reward specification

Clean-room exact-rational/Nat model of the pet reward and death formulas from
pre-cutover `PetRules.js`, `PetRuntime.js` and `NpcDied.js`:

* `ownerShare` (control item type / npc id): Baby Buffalo 12780, Baby Cougar
  12782, Baby Kookaburra 12781 -> 0.1; Sin Eater 12564 -> 1; all other types 0;
* owner-share split: pet base `exp*share` / `sp*share`; owner base
  `exp*(1-share)*(1-servitorPenalty)` / `sp*(1-share)`;
* pet damage shares: `share = min(1 - used, damage / npcMaxHp)`, `used += share`,
  remaining `max(0, 1 - used)` multiplies the party base EXP/SP; skipped pets
  (distance > 2500 or owner-share types) still consume their share;
* pet level penalty: `diff = petLevel - mobLevel`; `diff > 8 -> 0`,
  `diff > 5 -> 1 - diff/10`, otherwise 1;
* pet award caps: EXP `clamp(exp + max(0, round(exp*expRate)), 0, maxExp-1)`
  and SP `clamp(sp + max(0, round(sp*spRate)), 0, 2147483647)`;
* pet death loss: `round((exp(level+1) - exp(level)) * (6.5 - 0.07*level) / 100)`
  (C4/Lisvus death penalty applies only outside PvP/Siege zones and with
  delevel enabled; pre-cutover JS applies it unconditionally, recorded as a
  reference divergence), clamped by current EXP;
* pet revive: `round(lostExp * clamp(recovery, 0, 100) / 100)`.

The native server has no hot pet/summon reward domain yet (issue #322), so
these formulas are pure reference models pinned by oracle vectors; runtime f64
details, the 80-level pet table lookup and re-leveling remain tested-only. -/

namespace C4Spec.Pet

open C4Spec.Rewards

/-- `PetRules.POLICY.maxLevel`. -/
def maxLevel : Nat := 80

/-- `PetRules.POLICY.corpseMs`: 20 minutes. -/
def corpseMs : Nat := 1200000

/-- `PetRules.POLICY.rewardRadius`: 2-D pet reward radius. -/
def rewardRadius : Rat := 2500

/-- `PetRules.TYPES[*].ownerShare` keyed by npc id. -/
def ownerSharePct (npcId : Nat) : Rat :=
  if npcId = 12780 ∨ npcId = 12782 ∨ npcId = 12781 then 1 / 10
  else if npcId = 12564 then 1
  else 0

/-- Pet base EXP from a member share: `exp * share`. -/
def petOwnerAwardExpBase (exp : Nat) (share : Rat) : Rat :=
  (exp : Rat) * share

/-- Pet base SP from a member share: `sp * share`. -/
def petOwnerAwardSpBase (sp : Nat) (share : Rat) : Rat :=
  (sp : Rat) * share

/-- Owner base EXP after the owner share and servitor EXP penalty
    (`NpcDied`: `exp * (1 - share) * (1 - servitorPenalty)`). -/
def ownerAwardExpBase (exp : Nat) (share servitorPenalty : Rat) : Rat :=
  (exp : Rat) * (1 - share) * (1 - servitorPenalty)

/-- Owner base SP after the owner share (`NpcDied`: `sp * (1 - share)`). -/
def ownerAwardSpBase (sp : Nat) (share : Rat) : Rat :=
  (sp : Rat) * (1 - share)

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

/-- Pet damage-share level penalty (`PetRules.levelPenalty`). -/
def levelPenalty (petLevel mobLevel : Nat) : Rat :=
  if petLevel > mobLevel + 8 then 0
  else if petLevel > mobLevel + 5 then
    1 - ((petLevel - mobLevel : Nat) : Rat) / 10
  else 1

/-- `PetRules.deathLoss`: `round(delta * (6.5 - 0.07*level) / 100)`. -/
def deathLoss (level delta : Nat) : Nat :=
  roundHalfUpClamped ((delta : Rat) * (13 / 2 - (7 / 100) * (level : Rat)) / 100)

/-- JS pet death EXP after the loss: `exp - min(exp, loss)` = `max(0, exp - lost)`. -/
def expAfterDeathLoss (exp lost : Nat) : Nat :=
  exp - min exp lost

/-- Pet revive restore: `round(lostExp * clamp(recovery, 0, 100) / 100)`. -/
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
`(1 - ownerShare) * (1 - servitorPenalty)` factor. -/
def petRewardPipelineOwnerBase (adjustedExp remaining ownerShare servitorPenalty : Rat) : Rat :=
  partyBaseExp adjustedExp remaining * (1 - ownerShare) * (1 - servitorPenalty)

/-- Pet side of the same pipeline: `pet base = base * remaining * ownerShare`. -/
def petRewardPipelinePetBase (adjustedExp remaining ownerShare : Rat) : Rat :=
  partyBaseExp adjustedExp remaining * ownerShare

/-- Gain added by one pet EXP award before capping: `max(0, round(exp * expRate))`. -/
def petAwardExpGain (exp : Nat) (expRate : Rat) : Nat :=
  roundHalfUpClamped ((exp : Rat) * expRate)

end C4Spec.Pet
