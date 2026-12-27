import Init
import C4Spec.Rewards

/-! # Chronicle 4 resurrection specification

Clean-room exact-rational model of the C4 resurrection family (Goal v13 final
reference model; clean-core runtime adoption is tracked separately):

* Resurrection (1016) and Mass Resurrection (1254) EXP recovery percent:
  `restore = clamp(base * witMod, 0, 100)` when `witMod < 1` (`WIT < 20`), and
  `restore = clamp(base * witMod, base, min(base + 20, 100))` when `1 ≤ witMod`
  (`WIT ≥ 20`), for `0 < base < 100`, with `base >= 100` returning `100` (when
  `1 ≤ witMod`) and `base <= 0` returning `0`;
* the WIT-scaling scope: only 1016/1254 are WIT-scaled, while scrolls
  2014/2049/2062 and pet 2179 use raw base power;
* C4 WIT factor table `1 + wit_bonus/100` (WIT 1 = 0.40, WIT 20 = 1.00,
  WIT 99 = 47.20) and the final pet resurrection recovery
  `clamp(min(100, power + 20, WIT factor × power), 0, 100)` for unclamped power;
* Mass Resurrection (1254) target selection: dead clan/alliance members in the
  caster-centered radius, and the four-build reference scope dead pledge / friend within range 200;
* death-exp restoration `min(expLost, round(expLost * percent / 100))` capped at
  `expBeforeDeath`, and the single-use pending-entitlement lifecycle;
* pet revive lost-EXP restore `round(lostExp * clamp(recovery, 0, 100) / 100)`
  and its WIT-factor form `petReviveRestoredExpWit`.

When `WIT < 20` (`witMod < 1`), recovery scales below `base` clamped to `[0, 100]`;
when `WIT ≥ 20` (`1 ≤ witMod`), recovery is floored at `base` and capped at
`min(base + 20, 100)`. The exact rational formulas and the selection/lifecycle
contracts are modelled here; the skill base-power lookup is data and is pinned
by oracle vectors. -/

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

/-- Resurrection EXP recovery percent with caster WIT modifier scaling.
When `witMod < 1` (`WIT < 20`), scales below `base` clamped to `[0, 100]`.
When `1 ≤ witMod` (`WIT >= 20`), floors at `base` and caps at `min(base + 20, 100)`. -/
def resurrectRestorePct (base witMod : Rat) : Rat :=
  if base ≤ 0 then 0
  else if witMod < 1 then clampBetween (base * witMod) 0 100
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

/-! ## Goal v13 final pet resurrection WIT factor and mass resurrection -/

/-- C4 WIT attribute-bonus table (`wit_bonus` attribute 1..99, hundredths of
a percent); out-of-range clamp to the boundary entries. -/
def witAttributeBonus (wit : Nat) : Int :=
  if wit < 1 then -60 else if 99 < wit then 4620 else
  match wit with
  | 1 => -60
  | 2 => -58
  | 3 => -56
  | 4 => -54
  | 5 => -52
  | 6 => -49
  | 7 => -47
  | 8 => -44
  | 9 => -42
  | 10 => -39
  | 11 => -36
  | 12 => -32
  | 13 => -29
  | 14 => -25
  | 15 => -22
  | 16 => -18
  | 17 => -14
  | 18 => -9
  | 19 => -5
  | 20 => 0
  | 21 => 5
  | 22 => 10
  | 23 => 16
  | 24 => 22
  | 25 => 28
  | 26 => 34
  | 27 => 41
  | 28 => 48
  | 29 => 55
  | 30 => 63
  | 31 => 71
  | 32 => 80
  | 33 => 89
  | 34 => 98
  | 35 => 108
  | 36 => 118
  | 37 => 129
  | 38 => 141
  | 39 => 153
  | 40 => 165
  | 41 => 179
  | 42 => 193
  | 43 => 207
  | 44 => 223
  | 45 => 239
  | 46 => 256
  | 47 => 273
  | 48 => 292
  | 49 => 312
  | 50 => 332
  | 51 => 354
  | 52 => 376
  | 53 => 400
  | 54 => 425
  | 55 => 452
  | 56 => 479
  | 57 => 508
  | 58 => 539
  | 59 => 570
  | 60 => 604
  | 61 => 639
  | 62 => 676
  | 63 => 715
  | 64 => 756
  | 65 => 799
  | 66 => 843
  | 67 => 891
  | 68 => 940
  | 69 => 992
  | 70 => 1047
  | 71 => 1104
  | 72 => 1164
  | 73 => 1227
  | 74 => 1294
  | 75 => 1364
  | 76 => 1437
  | 77 => 1514
  | 78 => 1594
  | 79 => 1679
  | 80 => 1768
  | 81 => 1861
  | 82 => 1959
  | 83 => 2062
  | 84 => 2170
  | 85 => 2284
  | 86 => 2403
  | 87 => 2528
  | 88 => 2660
  | 89 => 2798
  | 90 => 2943
  | 91 => 3095
  | 92 => 3255
  | 93 => 3422
  | 94 => 3598
  | 95 => 3783
  | 96 => 3977
  | 97 => 4181
  | 98 => 4395
  | 99 => 4620
  | _ => 0

/-- Caster WIT factor `1 + wit_bonus/100` (WIT 1 = 0.40, WIT 20 = 1.00,
WIT 99 = 47.20). -/
def witFactor (wit : Nat) : Rat := 1 + (witAttributeBonus wit : Rat) / 100

/-- Pet/character resurrection recovery percent from an unclamped effect power
and caster factor: `clamp(min(100, power + 20, factor × power), 0, 100)`. -/
def resurrectRecoveryPct (power : Int) (factor : Rat) : Rat :=
  clampRestorePercent (min (min ((power : Rat) + 20) 100) (factor * (power : Rat)))

def petResurrectRecoveryPct (power : Int) (wit : Nat) : Rat :=
  resurrectRecoveryPct power (witFactor wit)

/-- Pet revive restored EXP using the WIT-factor recovery model. -/
def petReviveRestoredExpWit (lostExp : Nat) (power : Int) (wit : Nat) : Nat :=
  petReviveRestoredExp lostExp (petResurrectRecoveryPct power wit)

/-- Final Mass Resurrection (1254) affect range. -/
def massResurrectAffectRange : Rat := 200

structure MassResurrectPtsCaster where
  id : Nat
  clanId : Nat
  partyId : Nat
  x : Rat
  y : Rat

structure MassResurrectPtsCandidate where
  id : Nat
  clanId : Nat
  partyId : Nat
  dead : Bool
  x : Rat
  y : Rat

def massPtsSquaredDistance (c : MassResurrectPtsCaster) (t : MassResurrectPtsCandidate) : Rat :=
  (c.x - t.x) * (c.x - t.x) + (c.y - t.y) * (c.y - t.y)

/-- Final Mass Resurrection target selection: dead pledge (same non-zero clan)
or friend (same non-zero party), not the caster, within affect range 200. -/
def massResurrectPtsEligible (c : MassResurrectPtsCaster)
    (t : MassResurrectPtsCandidate) : Prop :=
  t.id ≠ c.id ∧ t.dead = true ∧
    ((0 < c.clanId ∧ t.clanId = c.clanId) ∨ (0 < c.partyId ∧ t.partyId = c.partyId)) ∧
    massPtsSquaredDistance c t ≤ massResurrectAffectRange * massResurrectAffectRange

end C4Spec.Resurrect
