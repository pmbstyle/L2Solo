import C4Spec.Rewards

/-! # Chronicle 4 quest state, item reward and beginner policy specification

Clean-room model of the deterministic quest transition, item reward and
beginner-reward policy rules (pre-cutover `QuestState.js`, `QuestStep.js`,
`QuestService.js`, `BeginnerReward.js`):

* quest state is `created` / `started` / `completed`; every applied step bumps
  a monotonically increasing revision and writes only when the expected
  `(state, variables)` snapshot matches (compare-and-swap);
* repeatable exit resets to `created` and clears variables; non-repeatable exit
  sets `completed`; a completed quest cannot be started again;
* item gives are exact (stackable one stack of `amount`, otherwise `amount`
  unit items); takes consume held unequipped items, except the owning trial's
  equipped quest weapon (Q212->3027, Q218->3026, Q224->3028, Q229->3029, per
  pre-cutover `Database.applyQuestStep`); quest objective quantities
  are never rate-scaled (`questDrop = 1`); an optional capacity check refuses
  the whole step;
* beginner shots: policy `strict` / `grant` / `always` (default `strict`) over
  flag `eligible` / `notEligible` / `unknown`; a grant increments the receipt
  counter once while below the threshold and chooses `5790` (spiritshot) for
  mystics or `5789` (soulshot) otherwise; the new-character flag is eligible
  for `always` or when the account has no existing character.

Runtime persistence/CAS transactions (`character_quests`), DB error paths,
inventory capacity data and the hot packet sequence remain tested-only via
oracle vectors and runtime tests. -/

namespace C4Spec.QuestState

inductive QuestStatus where
  | created
  | started
  | completed
  deriving DecidableEq, Repr

structure QuestState where
  status : QuestStatus
  revision : Nat
  variables : List (String × String)
  deriving DecidableEq, Repr

def emptyState : QuestState :=
  { status := QuestStatus.created, revision := 0, variables := [] }

/-- Compare-and-swap step: apply only when `cur = expected`; bump revision once. -/
def applyCas (cur expected : QuestState) (nextStatus : QuestStatus)
    (nextVariables : List (String × String)) : Option QuestState :=
  if cur = expected then
    some { status := nextStatus, revision := cur.revision + 1, variables := nextVariables }
  else none

/-- `QuestState.exit(repeatable)`: repeatable resets to created with empty
    variables; non-repeatable marks completed and keeps the variables. -/
def exitQuest (cur : QuestState) (repeatable : Bool) : QuestState :=
  if repeatable then
    { cur with status := QuestStatus.created, variables := [] }
  else
    { cur with status := QuestStatus.completed }

/-- Completed quests are not started again. -/
def canStart (cur : QuestState) : Bool :=
  decide (cur.status ≠ QuestStatus.completed)

/-- `ProgressionRates.questDrop` is always 1: quest objective quantities are not scaled. -/
def questDropRate : Nat := 1

/-- Authored objective quantity after the quest-drop invariant. -/
def objectiveQuantity (authored : Nat) : Nat := authored * questDropRate

/-- Item give shape: `(rows, perRowAmount)`. -/
def givePlan (stackable : Bool) (amount : Nat) : Nat × Nat :=
  if stackable then (1, amount) else (amount, 1)

/-- Exact item take: `some held - take` when enough is held, otherwise `none`. -/
def takeHeld (held take : Nat) : Option Nat :=
  if take ≤ held then some (held - take) else none

/-- The owning trial may retire its currently wielded quest weapon:
    `Database.applyQuestStep` maps Q212->3027, Q218->3026, Q224->3028, Q229->3029. -/
def trialWeaponFor : Nat → Option Nat
  | 212 => some 3027
  | 218 => some 3026
  | 224 => some 3028
  | 229 => some 3029
  | _ => none

/-- Take eligibility: equipped items are never taken, except the wielding
    trial's own quest weapon (per-quest mapping `trialWeaponFor`). -/
def takeItemEligible (equipped : Bool) (selfId questId : Nat) : Bool :=
  if equipped then decide (trialWeaponFor questId = some selfId) else true

/-- Optional inventory capacity admission (`checkCapacity`). -/
def capacityAdmits (freeSlots needed : Nat) : Bool := decide (needed ≤ freeSlots)

inductive NewbiePolicy where
  | strict
  | grant
  | always
  deriving DecidableEq, Repr

inductive NewbieFlag where
  | eligible
  | notEligible
  | unknown
  deriving DecidableEq, Repr

/-- `QuestNative.beginnerIsEligible(policy, flag)`. -/
def newbieEligible : NewbiePolicy → NewbieFlag → Bool
  | .always, _ => true
  | _, .eligible => true
  | _, .notEligible => false
  | .grant, .unknown => true
  | .strict, .unknown => false

/-- `BeginnerReward.plan`: `some (itemId, received)` when an eligible character
    is below the threshold, otherwise `none`. -/
def beginnerPlan (policy : NewbiePolicy) (flag : NewbieFlag) (received threshold : Nat)
    (mage : Bool) : Option (Nat × Nat) :=
  if !newbieEligible policy flag then none
  else if received ≥ threshold then none
  else some ((if mage then 5790 else 5789), received + 1)

/-- `newbieFlagForNewCharacter(policy, existingCount)`. -/
def newbieFlagForNewCharacter (policy : NewbiePolicy) (existing : Nat) : NewbieFlag :=
  if policy = .always then .eligible
  else if existing = 0 then .eligible else .notEligible

end C4Spec.QuestState
