import Init
import C4Spec.Rewards

/-! # Chronicle 4 resurrection specification

Clean-room exact-rational model of the C4 resurrection family:

* Resurrection (1016) and Mass Resurrection (1254) EXP recovery percent:
  `restore = clamp(base * witMod, base, min(base + 20, 100))` for `0 < base < 100`,
  with `base >= 100` returning `100` and `base <= 0` returning `0`;
* the WIT-scaling scope: only 1016/1254 are WIT-scaled, while scrolls
  2014/2049/2062 and pet 2179 use raw base power;
* Mass Resurrection (1254) corpse-ally target selection (dead clan/alliance
  members in the caster-centered radius);
* death-exp restoration `min(expLost, round(expLost * percent / 100))` capped at
  `expBeforeDeath`, and the single-use pending-entitlement lifecycle;
* pet revive lost-EXP restore `round(lostExp * clamp(recovery, 0, 100) / 100)`.

The lower clamp is `base` as fixed by the spec rule: the caster's WIT scaling
never reduces recovery below the spell's base percentage. The runtime `f64`
implementation (`calc_resurrect_restore_pct`) computes the same expression with
`f64` arithmetic; bit-exact `f64`, WIT base-stat table lookup, the skill
base-power tables and pet level recomputation are tested-only by oracle
vectors and Rust tests.

The skill base-power lookup is data (Lisvus skill XML / pre-cutover
`data/Skills/Active/active.json`) and is not modelled here; the rational
formulas and the selection/lifecycle contracts are. -/

namespace C4Spec.Resurrect

open C4Spec.Rewards

/-- Clamp a restore/recovery percentage into `[0, 100]` (JS
`Math.max(0, Math.min(100, Number(value) || 0))`). -/
def clampRestorePercent (p : Rat) : Rat :=
  if p < 0 then 0 else if 100 < p then 100 else p

/-- Clamp `x` into `[lo, hi]`. -/
def clampBetween (x lo hi : Rat) : Rat :=
  if x < lo then lo else if hi < x then hi else x

/-- Upper recovery cap `min(base + 20, 100)`. -/
def resurrectCap (base : Rat) : Rat :=
  if base + 20 ≤ 100 then base + 20 else 100

/-- Resurrection EXP recovery percent with caster WIT modifier scaling. -/
def resurrectRestorePct (base witMod : Rat) : Rat :=
  if base ≤ 0 then 0
  else if 100 ≤ base then 100
  else clampBetween (base * witMod) base (resurrectCap base)

/-- WIT-scaling scope: only Resurrection (1016) and Mass Resurrection (1254)
scale their base recovery by caster WIT; scrolls 2014/2049/2062 and pet 2179
use raw base power. -/
def witScopedSkill (skillId : Nat) : Bool :=
  skillId = 1016 || skillId = 1254

/-- Apply the WIT-scaling scope to a skill's base recovery percent. -/
def skillRecoveryPct (skillId : Nat) (basePower witMod : Rat) : Rat :=
  if witScopedSkill skillId then resurrectRestorePct basePower witMod else basePower

/-- Caster view for mass resurrection target selection (`Attack.resolveSkillTargets`). -/
structure MassResurrectCaster where
  id : Nat
  clanId : Nat
  allyId : Nat
  x : Rat
  y : Rat

/-- Candidate player view for mass resurrection target selection. -/
structure MassResurrectCandidate where
  id : Nat
  clanId : Nat
  allyId : Nat
  dead : Bool
  x : Rat
  y : Rat

/-- Squared 2-D distance (JS `distance2d(actor, target) <= radius` is
equivalent to `dx^2 + dy^2 <= radius^2` for `radius >= 0`). -/
def massSquaredDistance (c : MassResurrectCaster) (t : MassResurrectCandidate) : Rat :=
  (c.x - t.x) * (c.x - t.x) + (c.y - t.y) * (c.y - t.y)

/-- `Attack.resolveSkillTargets` `corpse_ally` selection: dead, not the caster,
same clan (clan id > 0) or same alliance (alliance id > 0), and inside the
caster-centered radius (no radius filter when `radius <= 0`). -/
def massResurrectEligible (radius : Rat) (c : MassResurrectCaster)
    (t : MassResurrectCandidate) : Prop :=
  t.id ≠ c.id ∧
    t.dead = true ∧
    ((0 < c.clanId ∧ t.clanId = c.clanId) ∨ (0 < c.allyId ∧ t.allyId = c.allyId)) ∧
    (radius ≤ 0 ∨ massSquaredDistance c t ≤ radius * radius)

/-- `DeathExperience.calculateRestoration` restore credit:
`min(expLost, round(expLost * percent / 100))`. -/
def deathRestoreCredit (expLost : Nat) (percent : Rat) : Nat :=
  min expLost (roundHalfUpClamped ((expLost : Rat) * clampRestorePercent percent / 100))

/-- Total EXP after one restoration: `min(expBeforeDeath, currentExp + credit)`. -/
def deathRestoreTotal (expLost currentExp expBefore : Nat) (percent : Rat) : Nat :=
  min expBefore (currentExp + deathRestoreCredit expLost percent)

/-- `calculateRestoration` / `restoreCharacterDeathExperience` restored EXP:
`max(0, totalExp - currentExp)`. -/
def deathRestoredExp (expLost currentExp expBefore : Nat) (percent : Rat) : Nat :=
  deathRestoreTotal expLost currentExp expBefore percent - currentExp

/-- `PetRuntime.revive`: `round(lostExp * clamp(recovery, 0, 100) / 100)`. -/
def petReviveRestoredExp (lostExp : Nat) (recovery : Rat) : Nat :=
  roundHalfUpClamped ((lostExp : Rat) * clampRestorePercent recovery / 100)

/-- `character_death_experience` pending entitlement state. -/
structure Entitlement where
  expLost : Nat
  expBefore : Nat
  pending : Bool

/-- `Database.restoreCharacterDeathExperience`: consumes a pending entitlement
once, returning the restored EXP and the resolved state; missing or already
resolved rows return `none`. -/
def entitlementRestore (e : Entitlement) (currentExp : Nat) (percent : Rat) :
    Option (Nat × Entitlement) :=
  if e.pending then
    some (deathRestoredExp e.expLost currentExp e.expBefore percent,
      { e with pending := false })
  else
    none

/-- `Database.clearCharacterDeathExperience`: resolves the entitlement without
restoring EXP. -/
def entitlementClear (e : Entitlement) : Entitlement :=
  { e with pending := false }

end C4Spec.Resurrect
