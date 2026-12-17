import C4Spec.QuestState

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.QuestState

open C4Spec.QuestState

theorem applyCas_match (cur : QuestState) (status : QuestStatus)
    (variables : List (String × String)) :
    applyCas cur cur status variables =
      some { status := status, revision := cur.revision + 1, variables := variables } := by
  unfold applyCas
  simp

theorem applyCas_mismatch {cur expected : QuestState} (h : cur ≠ expected)
    (status : QuestStatus) (variables : List (String × String)) :
    applyCas cur expected status variables = none := by
  unfold applyCas
  simp [h]

theorem applyCas_revision_succ {cur expected next : QuestState}
    {status : QuestStatus} {variables : List (String × String)}
    (h : applyCas cur expected status variables = some next) :
    next.revision = cur.revision + 1 := by
  unfold applyCas at h
  split at h
  · injection h with hnext
    subst hnext
    rfl
  · simp at h

theorem applyCas_some_status {cur expected next : QuestState}
    {status : QuestStatus} {variables : List (String × String)}
    (h : applyCas cur expected status variables = some next) :
    next.status = status := by
  unfold applyCas at h
  split at h
  · injection h with hnext
    subst hnext
    rfl
  · simp at h

theorem applyCas_some_variables {cur expected next : QuestState}
    {status : QuestStatus} {variables : List (String × String)}
    (h : applyCas cur expected status variables = some next) :
    next.variables = variables := by
  unfold applyCas at h
  split at h
  · injection h with hnext
    subst hnext
    rfl
  · simp at h

theorem exitQuest_repeatable_status (cur : QuestState) :
    (exitQuest cur true).status = QuestStatus.created := by
  unfold exitQuest
  simp

theorem exitQuest_repeatable_variables (cur : QuestState) :
    (exitQuest cur true).variables = [] := by
  unfold exitQuest
  simp

theorem exitQuest_nonrepeatable_status (cur : QuestState) :
    (exitQuest cur false).status = QuestStatus.completed := by
  unfold exitQuest
  simp

theorem exitQuest_nonrepeatable_variables (cur : QuestState) :
    (exitQuest cur false).variables = cur.variables := by
  unfold exitQuest
  simp

theorem exitQuest_repeatable_revision (cur : QuestState) :
    (exitQuest cur true).revision = cur.revision := by
  unfold exitQuest
  simp

theorem canStart_created : canStart { status := QuestStatus.created, revision := 0, variables := [] } = true := by
  decide

theorem canStart_started : canStart { status := QuestStatus.started, revision := 0, variables := [] } = true := by
  decide

theorem canStart_completed : canStart { status := QuestStatus.completed, revision := 0, variables := [] } = false := by
  decide

theorem canStart_iff (cur : QuestState) : canStart cur = true ↔ cur.status ≠ QuestStatus.completed := by
  unfold canStart
  simp

theorem questDropRate_eq : questDropRate = 1 := rfl

theorem objectiveQuantity_eq (authored : Nat) : objectiveQuantity authored = authored := by
  unfold objectiveQuantity questDropRate
  simp

theorem givePlan_total (stackable : Bool) (amount : Nat) :
    (givePlan stackable amount).1 * (givePlan stackable amount).2 = amount := by
  cases stackable <;> simp [givePlan]

theorem givePlan_stackable (amount : Nat) : givePlan true amount = (1, amount) := rfl

theorem givePlan_nonstackable (amount : Nat) : givePlan false amount = (amount, 1) := rfl

theorem takeHeld_some_iff {held take : Nat} :
    (∃ rest, takeHeld held take = some rest) ↔ take ≤ held := by
  unfold takeHeld
  split <;> simp_all

theorem takeHeld_conservation {held take rest : Nat}
    (h : takeHeld held take = some rest) : rest + take = held := by
  unfold takeHeld at h
  split at h
  · injection h with hrest
    rw [← hrest]
    omega
  · simp at h

theorem takeHeld_refuse {held take : Nat} (h : held < take) : takeHeld held take = none := by
  unfold takeHeld
  simp [Nat.not_le.mpr h]

theorem takeHeld_ok {held take : Nat} (h : take ≤ held) :
    takeHeld held take = some (held - take) := by
  unfold takeHeld
  simp [h]

theorem trialWeaponFor_212 : trialWeaponFor 212 = some 3027 := rfl

theorem trialWeaponFor_218 : trialWeaponFor 218 = some 3026 := rfl

theorem trialWeaponFor_224 : trialWeaponFor 224 = some 3028 := rfl

theorem trialWeaponFor_229 : trialWeaponFor 229 = some 3029 := rfl

theorem takeItemEligible_unequipped (selfId questId : Nat) :
    takeItemEligible false selfId questId = true := by
  simp [takeItemEligible]

theorem takeItemEligible_equipped (selfId questId : Nat) :
    takeItemEligible true selfId questId = decide (trialWeaponFor questId = some selfId) := by
  simp [takeItemEligible]

theorem takeItemEligible_trial_equipped_212 : takeItemEligible true 3027 212 = true := by
  simp [takeItemEligible, trialWeaponFor]

theorem takeItemEligible_trial_equipped_218 : takeItemEligible true 3026 218 = true := by
  simp [takeItemEligible, trialWeaponFor]

theorem takeItemEligible_trial_mismatch : takeItemEligible true 3026 212 = false := by
  simp [takeItemEligible, trialWeaponFor]

theorem takeItemEligible_equipped_non_trial : takeItemEligible true 10 212 = false := by
  simp [takeItemEligible, trialWeaponFor]

theorem capacityAdmits_iff (freeSlots needed : Nat) :
    capacityAdmits freeSlots needed = true ↔ needed ≤ freeSlots := by
  unfold capacityAdmits
  simp

theorem newbieEligible_strict_eligible : newbieEligible .strict .eligible = true := rfl

theorem newbieEligible_strict_not : newbieEligible .strict .notEligible = false := rfl

theorem newbieEligible_strict_unknown : newbieEligible .strict .unknown = false := rfl

theorem newbieEligible_grant_eligible : newbieEligible .grant .eligible = true := rfl

theorem newbieEligible_grant_not : newbieEligible .grant .notEligible = false := rfl

theorem newbieEligible_grant_unknown : newbieEligible .grant .unknown = true := rfl

theorem newbieEligible_always (flag : NewbieFlag) : newbieEligible .always flag = true := by
  cases flag <;> rfl

theorem beginnerPlan_ineligible {policy : NewbiePolicy} {flag : NewbieFlag}
    (h : newbieEligible policy flag = false) (received threshold : Nat) (mage : Bool) :
    beginnerPlan policy flag received threshold mage = none := by
  unfold beginnerPlan
  simp [h]

theorem beginnerPlan_threshold {policy : NewbiePolicy} {flag : NewbieFlag}
    (received threshold : Nat) (mage : Bool) (h : threshold ≤ received) :
    beginnerPlan policy flag received threshold mage = none := by
  unfold beginnerPlan
  simp [h]

theorem beginnerPlan_grant {policy : NewbiePolicy} {flag : NewbieFlag}
    {received threshold : Nat} {mage : Bool}
    (helig : newbieEligible policy flag = true) (hbelow : ¬ threshold ≤ received) :
    beginnerPlan policy flag received threshold mage =
      some ((if mage then 5790 else 5789), received + 1) := by
  unfold beginnerPlan
  simp [helig, hbelow]

theorem beginnerPlan_mage_item {policy : NewbiePolicy} {flag : NewbieFlag}
    {received threshold : Nat} (helig : newbieEligible policy flag = true)
    (hbelow : ¬ threshold ≤ received) :
    beginnerPlan policy flag received threshold true = some (5790, received + 1) := by
  rw [beginnerPlan_grant helig hbelow]
  rfl

theorem beginnerPlan_soulshot_item {policy : NewbiePolicy} {flag : NewbieFlag}
    {received threshold : Nat} (helig : newbieEligible policy flag = true)
    (hbelow : ¬ threshold ≤ received) :
    beginnerPlan policy flag received threshold false = some (5789, received + 1) := by
  rw [beginnerPlan_grant helig hbelow]
  rfl

theorem newbieFlagForNewCharacter_always (existing : Nat) :
    newbieFlagForNewCharacter .always existing = .eligible := by
  unfold newbieFlagForNewCharacter
  simp

theorem newbieFlagForNewCharacter_zero (policy : NewbiePolicy) :
    newbieFlagForNewCharacter policy 0 = .eligible := by
  cases policy <;> simp [newbieFlagForNewCharacter]

theorem newbieFlagForNewCharacter_existing_strict (existing : Nat) (h : existing ≠ 0) :
    newbieFlagForNewCharacter .strict existing = .notEligible := by
  unfold newbieFlagForNewCharacter
  simp [h]

theorem newbieFlagForNewCharacter_existing_grant (existing : Nat) (h : existing ≠ 0) :
    newbieFlagForNewCharacter .grant existing = .notEligible := by
  unfold newbieFlagForNewCharacter
  simp [h]

end C4Spec.Proofs.QuestState
