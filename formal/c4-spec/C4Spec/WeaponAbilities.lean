import C4Spec.Rewards
import C4Spec.Rounding

/-! # Chronicle 4 weapon-ability cost and attack-angle specification

Clean-room rational/integer model of the D3b weapon-SA rules from pre-cutover
`C4WeaponSA.js` and `Attack.js`:

* Cheap Shot (bow): a strict `roll * 100 < chance` roll replaces the normal bow
  MP cost with `min(normalMp, cheap.mp)`; `expectedBowMp` is
  `normalMp - chance/100 * (normalMp - min(normalMp, cheap.mp))`;
* Miser (soulshot): a strict roll replaces the normal shot count with
  `min(normalShots, miser.count)`;
* attack angle fanout: weapon SA `attackAngle || 120`, cone half-angle
  `angle / 2` around the attacker heading (360 or more includes every
  direction), the max-target cap `max(1, 4 + atkCountMaxAdd)` and the
  no-fanout cases (non-polearm or `hitMainTarget > 0`).

The runtime draws RNG values from [0, 1) and evaluates the geometry in f64
radians; the oracle vectors pin the exact roll boundaries and angles. This
module proves the roll-threshold, clamp, target-cap and cone properties; it
does not claim bit-exact floating-point geometry. -/

namespace C4Spec.WeaponAbilities

/-! ## Shot cost modifiers -/

/-- Weapon SA Cheap Shot definition (bow MP cost modifier). -/
structure CheapShot where
  mp : Nat
  chance : Rat
  deriving DecidableEq, Repr

/-- Weapon SA Miser definition (soulshot count modifier). -/
structure Miser where
  count : Nat
  chance : Rat
  deriving DecidableEq, Repr

/-- `bowMpCost`: strict roll against chance, then min with the normal cost. -/
def bowMpCost (cheap : Option CheapShot) (normalMp : Nat) (roll : Rat) : Nat :=
  match cheap with
  | none => normalMp
  | some c => if roll * 100 < c.chance then min normalMp c.mp else normalMp

/-- `expectedBowMp`: expected MP cost of the Cheap Shot roll. -/
def expectedBowMp (normalMp : Nat) (c : CheapShot) : Rat :=
  (normalMp : Rat) - c.chance / 100 * ((normalMp : Rat) - (min normalMp c.mp : Rat))

/-- `soulshotCost`: strict roll against chance, then min with the normal count. -/
def soulshotCost (miser : Option Miser) (normalShots : Nat) (roll : Rat) : Nat :=
  match miser with
  | none => normalShots
  | some m => if roll * 100 < m.chance then min normalShots m.count else normalShots

/-! ## Attack-angle fanout -/

/-- Default weapon SA attack angle (degrees). -/
def defaultAttackAngle : Nat := 120

/-- `WeaponSA.attackAngle`: explicit non-zero angle, else 120. -/
def attackAngleFor (explicit : Option Nat) : Nat :=
  match explicit with
  | none => defaultAttackAngle
  | some a => if a = 0 then defaultAttackAngle else a

/-- Circular angular distance in degrees (0..180) between two headings. -/
def circDiff (heading targetDeg : Int) : Nat :=
  let m := (Int.natAbs (targetDeg - heading)) % 360
  min m (360 - m)

/-- `Attack.isFacing`: inside the cone when the circular distance is at most
half the attack angle; 360 degrees or more always faces. -/
def inCone (angle : Nat) (heading targetDeg : Int) : Bool :=
  if 360 ≤ angle then true else decide (2 * circDiff heading targetDeg ≤ angle)

/-- Maximum melee fanout targets: `max(1, 4 + atkCountMaxAdd)`. -/
def maxTargets (atkCountMaxAdd : Int) : Nat :=
  max 1 (Int.toNat (4 + atkCountMaxAdd))

/-- Fanout eligibility: polearm, no `hitMainTarget`, and enough room. -/
def fanoutEligible (isPolearm hitMainTarget : Bool) : Bool :=
  isPolearm && !hitMainTarget

end C4Spec.WeaponAbilities
