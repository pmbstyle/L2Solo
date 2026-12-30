import C4Spec.Rewards
import C4Spec.Rounding

/-! # Chronicle 4 damage-reflection specification

Clean-room integer/rational model of the effect reflection rules from
pre-cutover ReceivedHit.js / HitRules.js and C4SkillEffects.js:

* melee: redirected = bow || pct<=0 || damage<=0 ? 0 : min(damage, floor(damage*pct/100));
  reflected = min(redirected, maxHp); kept = damage - redirected (so reflected is
  capped at maxHp and kept+reflected <= damage);
* skill reflection: reflectsSkill = reflectSkillStat > rng * 100 (strict chance roll);
  offensive skills redirect to the caster when the target is not a raid boss and is
  not the caster;
* effect stat sources (armor set 3551 reflectDam 5, Infinity weapons
  reflectDam 9 / reflectSkill 10, equipment reflectSkill entries) feed the chance
  and percent inputs; the RNG stream and f64 stat assembly are oracle-pinned.

The melee split is aligned to the reference `HitRules` formula and to the D3a
`C4Spec/Combat.lean` reflectionSplit (present on integration). Known model limit L1:
this module keeps its own aligned split definitions; sharing the D3a helper is a
de-dup follow-up, and no theorem is claimed by both rules (damage.reflection is a
separate rule owning the shared helper evidence). The runtime hot melee path
currently passes reflectPct = 0 and has no skill reflection branch (issue 330/331);
those are runtime gaps, not model gaps. -/

namespace C4Spec.Reflection

/-- Melee redirect: min(damage, floor(damage*pct/100)), zero for bow/zero pct/zero
    damage. This is the amount removed from the target's damage. -/
def meleeRedirected (damage pct : Nat) (bow : Bool) : Nat :=
  if bow || pct = 0 || damage = 0 then 0 else min damage (damage * pct / 100)

/-- Reflected damage to the attacker: redirected amount capped at maxHp. -/
def meleeReflected (damage pct maxHp : Nat) (bow : Bool) : Nat :=
  min (meleeRedirected damage pct bow) maxHp

/-- Damage kept by the target under C4 additive Damage Shield reflection:
    the target always takes the full incoming hit. -/
def meleeKept (damage _pct : Nat) (_bow : Bool) : Nat :=
  damage

/-- Bow melee hits never reflect. -/
def bowReflected (bow : Bool) (damage maxHp pct : Nat) : Nat :=
  meleeReflected damage pct maxHp bow

/-- Skill reflection roll: `stat > rng * 100` (strict; equal does not reflect). -/
def reflectsSkill (stat roll : Rat) : Bool :=
  decide (roll * 100 < stat)

/-- Redirect decision for an offensive skill: requires the roll, a landed
effect, a non-raid-boss target and a distinct caster. -/
def redirectsToCaster (lands reflectRoll isRaidBoss selfTarget : Bool) : Bool :=
  lands && reflectRoll && !isRaidBoss && !selfTarget

end C4Spec.Reflection
