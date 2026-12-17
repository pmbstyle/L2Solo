import C4Spec.QuestRuntime
import C4Spec.Proofs.Quest

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.QuestRuntime

open C4Spec.QuestRuntime C4Spec.Quest C4Spec.Proofs.Quest

/-! Clean-room proofs for the quest runtime and declarative-engine rules. Every
each theorem is audited in `C4Spec/CheckAxioms.lean`. -/

theorem canStart_created : canStart .created true true = true := by decide
theorem canStart_started : canStart .started true true = false := by decide
theorem canStart_completed : canStart .completed true true = false := by decide
theorem canStart_prereq_missing : canStart .created true false = false := by decide
theorem canStart_identity_missing : canStart .created false true = false := by decide
theorem canStart_iff (status : QStatus) (identity prerequisite : Bool) :
    canStart status identity prerequisite = true ↔
      status = .created ∧ identity = true ∧ prerequisite = true := by
  unfold canStart
  constructor
  · intro h
    simp only [Bool.and_eq_true, decide_eq_true_eq] at h
    rcases h with ⟨⟨h1, h2⟩, h3⟩
    exact ⟨h1, h2, h3⟩
  · intro h
    rcases h with ⟨h1, h2, h3⟩
    simp [h1, h2, h3]

theorem talkCandidate_started : talkCandidate false .started = true := by decide
theorem talkCandidate_completed : talkCandidate false .completed = true := by decide
theorem talkCandidate_created_start : talkCandidate true .created = true := by decide
theorem talkCandidate_created_nonstart : talkCandidate false .created = false := by decide

theorem showQuestAllowed_started : showQuestAllowed false .started true = true := by decide
theorem showQuestAllowed_created_start : showQuestAllowed true .created true = true := by decide
theorem showQuestAllowed_created_nonstart : showQuestAllowed false .created true = false := by decide
theorem showQuestAllowed_unbound : showQuestAllowed true .started false = false := by decide
theorem showQuestAllowed_iff (isStartNpc : Bool) (status : QStatus) (npcBound : Bool) :
    showQuestAllowed isStartNpc status npcBound = true ↔
      npcBound = true ∧ talkCandidate isStartNpc status = true := by
  unfold showQuestAllowed; simp

theorem journalEntry_visible : journalEntry true true = true := by decide
theorem journalEntry_hidden : journalEntry true false = false := by decide
theorem journalEntry_unregistered : journalEntry false true = false := by decide

theorem dropRollHits_iff (rng chance : Rat) :
    dropRollHits rng chance = true ↔ rng < chance := by
  unfold dropRollHits; simp

theorem dropAmountClamp_full {amount cap held : Nat} (h : cap ≤ held) :
    dropAmountClamp amount cap held = 0 := by
  unfold dropAmountClamp; simp [h]
theorem dropAmountClamp_partial {amount cap held : Nat} (h : cap - held ≤ amount) :
    dropAmountClamp amount cap held = cap - held := by
  unfold dropAmountClamp
  by_cases hc : cap ≤ held
  · have hzero : cap - held = 0 := Nat.sub_eq_zero_of_le hc
    simp [hc, hzero]
  · simp [hc, Nat.min_eq_right h]
theorem dropAmountClamp_capped {amount cap held : Nat} (h : amount ≤ cap - held) :
    dropAmountClamp amount cap held = amount := by
  unfold dropAmountClamp
  by_cases hc : cap ≤ held
  · have hzero : cap - held = 0 := Nat.sub_eq_zero_of_le hc
    have ham : amount = 0 := by omega
    subst ham; simp [hc]
  · simp [hc, Nat.min_eq_left h]
theorem dropAmountClamp_le_amount (amount cap held : Nat) :
    dropAmountClamp amount cap held ≤ amount := by
  unfold dropAmountClamp
  split
  · omega
  · exact Nat.min_le_left _ _
theorem dropAmountClamp_le_remaining (amount cap held : Nat) :
    dropAmountClamp amount cap held ≤ (if cap ≤ held then 0 else cap - held) := by
  unfold dropAmountClamp
  split
  · simp
  · exact Nat.min_le_right _ _
theorem dropAmountClamp_never_exceeds_cap (amount cap held : Nat) (h : held ≤ cap) :
    held + dropAmountClamp amount cap held ≤ cap := by
  unfold dropAmountClamp
  by_cases hc : cap ≤ held
  · have heq : held = cap := Nat.le_antisymm h hc
    subst heq; simp
  · have hmin : min amount (cap - held) ≤ cap - held := Nat.min_le_right _ _
    have hsum : held + (cap - held) = cap := Nat.add_sub_of_le h
    simp only [hc, if_false]
    calc held + min amount (cap - held) ≤ held + (cap - held) := Nat.add_le_add_left hmin held
      _ = cap := hsum

theorem outcomeSelect_singleton (roll c : Rat) :
    outcomeSelect roll [c] = if roll < c then some 0 else none := by
  unfold outcomeSelect
  split <;> rfl
theorem outcomeSelect_two_first {roll c1 c2 : Rat} (h : roll < c1) :
    outcomeSelect roll [c1, c2] = some 0 := by
  simp [outcomeSelect, h]
theorem outcomeSelect_two_second {roll c1 c2 : Rat} (h1 : ¬ roll < c1) :
    outcomeSelect roll [c1, c2] = if roll - c1 < c2 then some 1 else none := by
  simp [outcomeSelect, h1]

theorem rewardChoiceRoll_eq (rng totalWeight : Rat) :
    rewardChoiceRoll rng totalWeight = rng * totalWeight := rfl
theorem rewardChoiceSelect_singleton (r : Rat) (w : Nat) :
    rewardChoiceSelect r [w] = 0 := rfl
theorem rewardChoiceSelect_two_first {r : Rat} {w1 w2 : Nat} (h : r < (w1 : Rat)) :
    rewardChoiceSelect r [w1, w2] = 0 := by
  simp [rewardChoiceSelect, h]
theorem rewardChoiceSelect_two_second {r : Rat} {w1 w2 : Nat} (h : ¬ r < (w1 : Rat)) :
    rewardChoiceSelect r [w1, w2] = 1 := by
  simp [rewardChoiceSelect, h]
theorem ifOwnedBranch_zero : ifOwnedBranch 0 = false := by decide
theorem ifOwnedBranch_one : ifOwnedBranch 1 = true := by decide
theorem ifOwnedBranch_positive {n : Nat} (h : 0 < n) : ifOwnedBranch n = true := by
  unfold ifOwnedBranch; simp [h]

theorem cashoutAdena_eq (unitSum bonus : Nat) (eligible : Bool) :
    cashoutAdena unitSum bonus eligible =
      unitSum + (if eligible then bonus else 0) := rfl
theorem cashoutAdena_ge_sum (unitSum bonus : Nat) (eligible : Bool) :
    unitSum ≤ cashoutAdena unitSum bonus eligible := by
  unfold cashoutAdena
  cases eligible <;> simp <;> omega
theorem cashoutAdena_no_bonus (unitSum : Nat) : cashoutAdena unitSum 500 false = unitSum := by
  unfold cashoutAdena; simp
theorem cashoutAdena_with_bonus (unitSum : Nat) : cashoutAdena unitSum 500 true = unitSum + 500 := by
  unfold cashoutAdena; simp

theorem abortKeeps_receipt : abortKeepsVar .receipt = true := by decide
theorem abortKeeps_completions : abortKeepsVar .completions = true := by decide
theorem abortKeeps_cashouts : abortKeepsVar .cashouts = true := by decide
theorem abortKeeps_other : abortKeepsVar .other = false := by decide

theorem finishStatus_repeatable : finishStatus true = .created := by decide
theorem finishStatus_nonrepeatable : finishStatus false = .completed := by decide
theorem rewardGranted_absent : rewardGranted false = true := by decide
theorem rewardGranted_present : rewardGranted true = false := by decide

theorem questSpawnOwnedBy_match : questSpawnOwnedBy 7 7 501 501 = true := by decide
theorem questSpawnOwnedBy_other_actor : questSpawnOwnedBy 7 8 501 501 = false := by decide
theorem questSpawnOwnedBy_other_quest : questSpawnOwnedBy 7 7 501 503 = false := by decide
theorem questSpawnOwnedBy_iff (oa qa oq q : Nat) :
    questSpawnOwnedBy oa qa oq q = true ↔ oa = qa ∧ oq = q := by
  unfold questSpawnOwnedBy; simp

theorem rewardAdena_eq (authored : Nat) (rate : Rat) :
    rewardAdena authored rate = questAdenaReward authored rate := rfl
theorem rewardAdena_zero_rate (authored : Nat) : rewardAdena authored 0 = 0 := by
  unfold rewardAdena; exact questAdenaReward_zero_rate authored
theorem rewardAdena_one_rate (authored : Nat) : rewardAdena authored 1 = authored := by
  unfold rewardAdena; exact questAdenaReward_one_rate authored
theorem rewardAdena_integer_rate (authored k : Nat) :
    rewardAdena authored (k : Rat) = authored * k := by
  unfold rewardAdena; exact questAdenaReward_of_integer_rate authored k

end C4Spec.Proofs.QuestRuntime
