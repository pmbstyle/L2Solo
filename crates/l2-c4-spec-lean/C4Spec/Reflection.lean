import C4Spec.Rewards

/-! # Chronicle 4 damage-reflection specification

Clean-room integer/rational model of the effect reflection rules from
pre-cutover ReceivedHit.js and C4SkillEffects.js (the D3a damage.reflection
rule owns the shared melee split helper; this module is the effect-side
contract):

* melee: reflected = min(maxHp, floor(damage * reflectPct / 100)); a bow melee
  hit reflects nothing; the attacker takes the reflected amount and the target
  takes the remainder;
* skill reflection: reflectsSkill = reflectSkillStat > rng * 100 (strict
  chance roll); offensive skills redirect to the caster when the target is not
  a raid boss and is not the caster;
* effect stat sources (armor set 3551 reflectDam 5, Infinity weapons
  reflectDam 9 / reflectSkill 10, equipment reflectSkill entries) feed the
  chance and percent inputs; the RNG stream and f64 stat assembly are
  oracle-pinned.

The runtime hot melee path currently passes reflectPct = 0 and has no skill
reflection branch (issue 330/331); those are runtime gaps, not model gaps. -/

namespace C4Spec.Reflection

/-- Melee reflection split: min(maxHp, floor(damage * pct / 100)). -/
def meleeReflected (damage maxHp pct : Nat) : Nat :=
  min maxHp (damage * pct / 100)

/-- Damage kept by the target after the reflection split. -/
def meleeKept (damage maxHp pct : Nat) : Nat :=
  damage - meleeReflected damage maxHp pct

/-- Bow melee hits never reflect. -/
def bowReflected (bow : Bool) (damage maxHp pct : Nat) : Nat :=
  if bow then 0 else meleeReflected damage maxHp pct

/-- Skill reflection roll: stat > rng * 100 (strict; equal does not reflect). -/
def reflectsSkill (stat roll : Rat) : Bool :=
  decide (roll * 100 < stat)

/-- Redirect decision for an offensive skill: requires the roll, a landed
effect, a non-raid-boss target and a distinct caster. -/
def redirectsToCaster (lands reflectRoll isRaidBoss selfTarget : Bool) : Bool :=
  lands && reflectRoll && !isRaidBoss && !selfTarget

end C4Spec.Reflection
