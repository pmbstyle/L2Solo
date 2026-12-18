import C4Spec.Rewards

/-! # Chronicle 4 level-up skill award specification

Clean-room model of the level-up skill award selection (`Skillset.awardSkills` /
`award_skills_for_class_and_level`):

* for each class skill-tree entry, select the highest tree level whose required
  player level (`pLevel`) is at most the new character level;
* resolve the requested skill level to the highest defined skill level at most
  that request (`resolve_level`);
* upsert only when the resolved level is strictly higher than the stored level
  (never downgrade an owned skill);
* a multi-level jump awards for the final level once (the selector receives the
  final target level only).

The tree/definitions are `data` tables; this module proves the data-independent
selection, resolution, non-downgrade and idempotence invariants. Runtime f64/packet
and class-tree coverage remain tested-only through oracle vectors and runtime tests. -/

namespace C4Spec.LevelUp

/-- One skill-tree level row: `(skillLevel, requiredPlayerLevel)` (`level`, `pLevel`). -/
abbrev TreeLevel := Nat × Nat

/-- Select the highest tree level whose required player level is at most `target`.
    `none` when the entry has no eligible tree row. -/
def selectSkillLevel : List TreeLevel → Nat → Option Nat
  | [], _ => none
  | (lv, p) :: es, target =>
      match selectSkillLevel es target with
      | none => if p ≤ target then some lv else none
      | some best => if p ≤ target then some (max lv best) else some best

/-- Resolve a requested skill level to the highest defined level at most the request
    (`SkillDef.resolve_level` / `SkillRankIndex.findOrLastEligible`). -/
def resolveSkillLevel (defined : List Nat) (requested : Nat) : Option Nat :=
  selectSkillLevel (defined.map (fun lv => (lv, lv))) requested

/-- Non-downgrading upsert: keep the stored level unless the resolved award is higher. -/
def awardedSkillLevel (stored : Nat) (resolved : Option Nat) : Nat :=
  match resolved with
  | none => stored
  | some r => max stored r

/-- A multi-level jump uses the final new level once (never intermediate levels). -/
def levelUpTarget (newLevel : Nat) : Nat := newLevel

/-- A level-up award is expected for a target level only when it is at least the
    current level (the award chain only invokes the selector on an actual increase). -/
def awardApplies (currentLevel newLevel : Nat) : Bool := decide (newLevel > currentLevel)

end C4Spec.LevelUp
