import C4Spec.Requirements
import C4Spec.Rounding

/-! # Chronicle 4 active skill-requirement, reagent and charge specification

Clean-room integer/boolean model of the D3b skill requirement rules from
pre-cutover Attack.js (skillUseConditionFailure), SkillItemRequirements.js,
ChargeLifecycle.js and createItem handling:

* ordered pre-cast requirement checks: HP cost, mounted physical restriction,
  summon validation, generic reagent count, createItem material count,
  required charges, weaponsAllowed mask, shield, standing, HP%-at-most,
  clan leader, elemental seeds, night and siege-attacker conditions; the first
  failing check decides the reported reason;
* charge lifecycle: add with cap (0 uncapped), consume with failure
  preservation, expiry and death clear;
* reagent consumption (skill types damage/effect/healPercent/siegeFlag only)
  and createItem material/product conversion on a successful landing.

The runtime f64/summon/siege wiring and packet ordering are tested-only; the
ordered checks, masks, charge caps and consumption conservation are proved. -/

namespace C4Spec.SkillReq

open C4Spec.Requirements
open C4Spec.Rounding

inductive Failure where
  | hpCost
  | mounted
  | summon
  | items
  | material
  | charges
  | weapon
  | shield
  | standing
  | hpPercent (pct : Nat)
  | clanLeader
  | elementalSeeds
  | night
  | siegeAttacker
  deriving DecidableEq, Repr

structure CastState where
  hp : Nat := 0
  maxHp : Nat := 0
  mounted : Bool := false
  spell : Bool := false
  skillId : Nat := 0
  isSummon : Bool := false
  summonValid : Bool := false
  itemCount : Nat := 0
  materialCount : Nat := 0
  charges : Nat := 0
  weaponKind : WeaponKind := .other
  weaponSlot : Nat := 7
  hasShield : Bool := false
  seated : Bool := false
  clanLeader : Bool := false
  elementalSeeds : Bool := false
  isNight : Bool := false
  siegeAttacker : Bool := false

structure CastReq where
  hpCost : Nat := 0
  physicalSkill : Bool := false
  spell : Bool := false
  summon : Bool := false
  genericReagent : Bool := false
  itemCount : Nat := 0
  createItemMaterial : Bool := false
  materialCount : Nat := 0
  charges : Nat := 0
  weaponsAllowed : Nat := 0
  shield : Bool := false
  standing : Bool := false
  hpPercentAtMost : Option Nat := none
  clanLeader : Bool := false
  elementalSeeds : Bool := false
  night : Bool := false
  siegeAttacker : Bool := false

/-- Weapon mask of the current gear (WeaponMask.computeWeaponMask). -/
def weaponMaskOf (s : CastState) : Nat :=
  computeWeaponMask s.weaponKind s.weaponSlot s.hasShield

/-- Ordered active-cast requirement evaluation; the first failing check wins. -/
def checkRequirements (s : CastState) (r : CastReq) : Option Failure :=
  if 0 < r.hpCost ∧ s.isSummon = true ∧ s.hp ≤ r.hpCost then some .hpCost
  else if s.mounted = true ∧ r.spell = false ∧ s.skillId ≠ 325 then some .mounted
  else if r.summon && !s.summonValid then some .summon
  else if r.genericReagent && s.itemCount < r.itemCount then some .items
  else if r.createItemMaterial && s.materialCount < r.materialCount then some .material
  else if 0 < r.charges ∧ s.charges < r.charges then some .charges
  else if r.weaponsAllowed ≠ 0 ∧ (r.weaponsAllowed &&& weaponMaskOf s) = 0 then some .weapon
  else if r.shield && !s.hasShield then some .shield
  else if r.standing && s.seated then some .standing
  else
    match r.hpPercentAtMost with
    | some pct =>
        if 0 < s.maxHp ∧ s.maxHp * pct < s.hp * 100 then some (.hpPercent pct)
        else if r.clanLeader && !s.clanLeader then some .clanLeader
        else if r.elementalSeeds && !s.elementalSeeds then some .elementalSeeds
        else if r.night && !s.isNight then some .night
        else if r.siegeAttacker && !s.siegeAttacker then some .siegeAttacker
        else none
    | none =>
        if r.clanLeader && !s.clanLeader then some .clanLeader
        else if r.elementalSeeds && !s.elementalSeeds then some .elementalSeeds
        else if r.night && !s.isNight then some .night
        else if r.siegeAttacker && !s.siegeAttacker then some .siegeAttacker
        else none

/-- HP cost payment at cast start: max(1, hp - cost), matching the reference
setHp(max(1, hp - consumedHp)); non-summons are never rejected by the gate. -/
def applyHpCost (hp cost : Nat) : Nat :=
  if 0 < cost then max 1 (hp - cost) else hp

/-- Charge expiry after 10 minutes clears the stack. -/
def expireCharges (_current : Nat) : Nat := 0

/-- Character death clears the charge stack. -/
def clearChargesOnDeath (_current : Nat) : Nat := 0

/-- Parameterized HP-percent gate message (reference string). -/
def hpPercentMessage (pct : Nat) : String :=
  "Can only be used when one's own remaining HP is " ++ toString pct ++ "% or less."

/-- Human-readable message for a failure reason (runtime strings). -/
def failureMessage : Failure → Option String
  | .hpCost => some "Not enough HP."
  | .mounted => some "Physical skills cannot be used while riding a strider."
  | .items => some "Not enough required items."
  | .material => some "Not enough required items."
  | .charges => some "Not enough charges."
  | .weapon => some "Incorrect weapon."
  | .shield => some "A shield must be equipped."
  | .standing => some "Cannot use while sitting."
  | .hpPercent pct => some (hpPercentMessage pct)
  | .elementalSeeds => some "Proper elemental seeds required."
  | _ => none

/-- Charge lifecycle: add one charge with an optional cap (0 = uncapped). -/
def addCharge (current maxCharges : Nat) : Nat :=
  if 0 < maxCharges then min maxCharges (current + 1) else current + 1

/-- Charge consume: succeeds when enough charges; failure preserves the count. -/
structure ChargeConsume where
  allowed : Bool
  charges : Nat
  deriving DecidableEq, Repr

def consumeCharge (current need : Nat) : ChargeConsume :=
  if current < need then { allowed := false, charges := current }
  else { allowed := true, charges := current - need }

/-- Skill types whose generic reagent is consumed (JS shouldConsumeSkillItems). -/
def shouldConsumeSkillItems (skillType : String) : Bool :=
  skillType == "damage" || skillType == "effect" ||
    skillType == "healPercent" || skillType == "siegeFlag"

/-- Generic reagent consumed at landing: only for consuming skill types when
the cast succeeds and the stack covers the requirement. -/
def reagentConsumed (skillType : String) (success : Bool) (owned required : Nat) : Nat :=
  if shouldConsumeSkillItems skillType && success && decide (required ≤ owned) then required else 0

/-- createItem landing result. -/
structure CreateItemResult where
  allowed : Bool
  materialConsumed : Nat
  productsCreated : Nat
  deriving DecidableEq, Repr

def createItemResult (success : Bool) (materialCount materialRequired productCount : Nat) :
    CreateItemResult :=
  if success && decide (materialRequired ≤ materialCount) then
    { allowed := true, materialConsumed := materialRequired, productsCreated := productCount }
  else
    { allowed := false, materialConsumed := 0, productsCreated := 0 }

end C4Spec.SkillReq
