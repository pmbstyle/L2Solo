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

/-! ## quest.talk_selection: full selection, alternatives and read-only hasTalk -/

def mkJournal (status : QStatus) (registered clientJournal : Bool) (cc : Option Nat)
    (cond : Nat) : JournalQuest :=
  { status := status, registered := registered, clientJournal := clientJournal,
    clientCondition := cc, condVar := cond }

theorem talkEligible_iff (c : TalkCand) :
    talkEligible c = true ↔
      c.npcBound = true ∧ (c.started = true ∨ c.completed = true ∨ c.startNpc = true) ∧
        c.canTalk = true := by
  unfold talkEligible
  simp [Bool.and_eq_true, or_assoc, and_assoc]

theorem talkCandidates_mem_iff (cands : List TalkCand) (c : TalkCand) :
    c ∈ talkCandidates cands ↔ c ∈ cands ∧ talkEligible c = true := by
  unfold talkCandidates
  rw [List.mem_filter]

theorem talkCandidates_excludes_unbound (cands : List TalkCand) (c : TalkCand)
    (h : c.npcBound = false) : c ∉ talkCandidates cands := by
  intro hmem
  have h1 := (talkCandidates_mem_iff cands c).mp hmem
  have h2 := (talkEligible_iff c).mp h1.2
  rw [h] at h2
  simp at h2

theorem pickStarted_mem (l : List TalkCand) (c : TalkCand) (h : pickStarted l = some c) :
    c ∈ l := by
  induction l with
  | nil => simp [pickStarted] at h
  | cons x xs ih =>
    unfold pickStarted at h
    by_cases hx : x.started = true
    · simp [hx] at h
      subst h
      simp
    · simp [hx] at h
      simp [ih h]

theorem pickStarted_started (l : List TalkCand) (c : TalkCand)
    (h : pickStarted l = some c) : c.started = true := by
  induction l with
  | nil => simp [pickStarted] at h
  | cons x xs ih =>
    unfold pickStarted at h
    by_cases hx : x.started = true
    · simp [hx] at h
      rw [← h]
      exact hx
    · simp [hx] at h
      exact ih h

theorem pickStarted_none_iff (l : List TalkCand) :
    pickStarted l = none ↔ ∀ c, c ∈ l → c.started = false := by
  induction l with
  | nil => simp [pickStarted]
  | cons x xs ih =>
    unfold pickStarted
    by_cases hx : x.started = true
    · have hfalse : ¬ (∀ c, c ∈ x :: xs → c.started = false) := by
        intro h
        have := h x (by simp)
        rw [hx] at this
        simp at this
      simp [hx, hfalse]
    · have hxf : x.started = false := by cases h : x.started <;> simp_all
      simp only [hxf, Bool.false_eq_true, if_false, ih]
      constructor
      · intro h c hc
        rcases List.mem_cons.mp hc with rfl | hmem
        · exact hxf
        · exact h c hmem
      · intro h c hc
        exact h c (by simp [hc])

theorem pickNonCompleted_mem (l : List TalkCand) (c : TalkCand)
    (h : pickNonCompleted l = some c) : c ∈ l := by
  induction l with
  | nil => simp [pickNonCompleted] at h
  | cons x xs ih =>
    unfold pickNonCompleted at h
    by_cases hx : (!x.completed) = true
    · simp [hx] at h
      subst h
      simp
    · simp [hx] at h
      simp [ih h]

theorem pickNonCompleted_completed (l : List TalkCand) (c : TalkCand)
    (h : pickNonCompleted l = some c) : c.completed = false := by
  induction l with
  | nil => simp [pickNonCompleted] at h
  | cons x xs ih =>
    unfold pickNonCompleted at h
    by_cases hx : (!x.completed) = true
    · simp [hx] at h
      rw [← h]
      simpa using hx
    · simp [hx] at h
      exact ih h

theorem pickNonCompleted_none_iff (l : List TalkCand) :
    pickNonCompleted l = none ↔ ∀ c, c ∈ l → c.completed = true := by
  induction l with
  | nil => simp [pickNonCompleted]
  | cons x xs ih =>
    by_cases hx : x.completed = true
    · have hnf : (!x.completed) = false := by simp [hx]
      unfold pickNonCompleted
      rw [hnf]
      simp only [Bool.false_eq_true, if_false]
      rw [ih]
      constructor
      · intro h c hc
        rcases List.mem_cons.mp hc with rfl | hmem
        · exact hx
        · exact h c hmem
      · intro h c hc
        exact h c (by simp [hc])
    · have hxf : x.completed = false := by cases h : x.completed <;> simp_all
      have hnt : (!x.completed) = true := by simp [hxf]
      have hl : pickNonCompleted (x :: xs) = some x := by
        unfold pickNonCompleted
        simp [hnt]
      have hfalse : ¬ (∀ c, c ∈ x :: xs → c.completed = true) := by
        intro h
        have := h x (by simp)
        rw [hxf] at this
        simp at this
      rw [hl]
      constructor
      · intro h; simp at h
      · intro h; exact absurd h hfalse

theorem pickFirst_none_iff (l : List TalkCand) : pickFirst l = none ↔ l = [] := by
  cases l <;> simp [pickFirst]

theorem pickFirst_mem (l : List TalkCand) (c : TalkCand) (h : pickFirst l = some c) :
    c ∈ l := by
  cases l with
  | nil => simp [pickFirst] at h
  | cons x xs =>
    simp [pickFirst] at h
    subst h
    simp

theorem selectTalk_none_iff (cands : List TalkCand) :
    selectTalk cands = none ↔ talkCandidates cands = [] := by
  unfold selectTalk
  cases hs : pickStarted (talkCandidates cands) with
  | some c =>
    simp only [hs]
    constructor
    · intro h; simp at h
    · intro hnil
      have hmem := pickStarted_mem _ _ hs
      rw [hnil] at hmem
      simp at hmem
  | none =>
    cases hn : pickNonCompleted (talkCandidates cands) with
    | some c =>
      simp only [hs, hn]
      constructor
      · intro h; simp at h
      · intro hnil
        have hmem := pickNonCompleted_mem _ _ hn
        rw [hnil] at hmem
        simp at hmem
    | none =>
      simp only [hs, hn]
      rw [pickFirst_none_iff]

theorem selectTalk_some_mem (cands : List TalkCand) (c : TalkCand)
    (h : selectTalk cands = some c) : c ∈ talkCandidates cands := by
  unfold selectTalk at h
  cases hs : pickStarted (talkCandidates cands) with
  | some s =>
    simp only [hs] at h
    simp only [Option.some.injEq] at h
    subst h
    exact pickStarted_mem _ _ hs
  | none =>
    cases hn : pickNonCompleted (talkCandidates cands) with
    | some s =>
      simp only [hs, hn] at h
      simp only [Option.some.injEq] at h
      subst h
      exact pickNonCompleted_mem _ _ hn
    | none =>
      simp only [hs, hn] at h
      exact pickFirst_mem _ _ h

theorem selectTalk_started_preferred (cands : List TalkCand) (c : TalkCand)
    (h : selectTalk cands = some c)
    (hex : ∃ s, s ∈ talkCandidates cands ∧ s.started = true) : c.started = true := by
  unfold selectTalk at h
  cases hs : pickStarted (talkCandidates cands) with
  | some s =>
    simp only [hs] at h
    simp only [Option.some.injEq] at h
    subst h
    exact pickStarted_started _ _ hs
  | none =>
    rcases hex with ⟨s, hsmem, hsstarted⟩
    have hnone := (pickStarted_none_iff _).mp hs
    have := hnone s hsmem
    rw [hsstarted] at this
    simp at this

theorem selectTalk_nonCompleted_preferred (cands : List TalkCand) (c : TalkCand)
    (h : selectTalk cands = some c)
    (hnoStart : ∀ s, s ∈ talkCandidates cands → s.started = false)
    (hex : ∃ s, s ∈ talkCandidates cands ∧ s.completed = false) : c.completed = false := by
  have hs : pickStarted (talkCandidates cands) = none := (pickStarted_none_iff _).mpr hnoStart
  unfold selectTalk at h
  rw [hs] at h
  simp only at h
  cases hn : pickNonCompleted (talkCandidates cands) with
  | some s =>
    simp only [hn] at h
    simp only [Option.some.injEq] at h
    subst h
    exact pickNonCompleted_completed _ _ hn
  | none =>
    simp only [hn] at h
    rcases hex with ⟨s, hsmem, hscomp⟩
    have hnone := (pickNonCompleted_none_iff _).mp hn
    have := hnone s hsmem
    rw [hscomp] at this
    simp at this

theorem alternativesShown_iff (cands : List TalkCand) :
    alternativesShown cands = true ↔
      ∃ c, selectTalk cands = some c ∧ c.started = false ∧ 1 < nonCompletedCount cands := by
  unfold alternativesShown
  cases h : selectTalk cands with
  | none => simp
  | some c =>
    simp only [Bool.and_eq_true, decide_eq_true_eq]
    constructor
    · intro hh
      exact ⟨c, rfl, by simpa using hh.1, hh.2⟩
    · intro hh
      rcases hh with ⟨c', hc', hs, hn⟩
      cases hc'
      simp [hs, hn]

theorem alternativesShown_started (cands : List TalkCand)
    (hex : ∃ s, s ∈ talkCandidates cands ∧ s.started = true) :
    alternativesShown cands = false := by
  cases h : alternativesShown cands with
  | false => rfl
  | true =>
    rcases (alternativesShown_iff cands).mp h with ⟨c, hsel, hs, _⟩
    have hstarted := selectTalk_started_preferred cands c hsel hex
    rw [hstarted] at hs
    simp at hs

theorem hasTalk_iff (cands : List TalkCand) :
    hasTalk cands = true ↔ talkCandidates cands ≠ [] := by
  unfold hasTalk
  rw [decide_eq_true_eq]
  constructor
  · intro h hnil
    rw [hnil] at h
    simp at h
  · intro hne
    have hlen : (talkCandidates cands).length ≠ 0 := by
      intro hzero
      exact hne (List.length_eq_zero_iff.mp hzero)
    exact Nat.pos_of_ne_zero hlen

theorem talkResult_stateAdvanced (cands : List TalkCand) :
    (talkResult cands).stateAdvanced = false := rfl

theorem talkResult_selected_iff (cands : List TalkCand) (id : Nat) :
    (talkResult cands).selected = some id ↔
      ∃ c, selectTalk cands = some c ∧ c.id = id := by
  unfold talkResult
  cases h : selectTalk cands with
  | none => simp [h]
  | some c =>
    simp only [h, Option.map_some, Option.some.injEq]
    constructor
    · intro hid; exact ⟨c, rfl, hid⟩
    · intro hh
      rcases hh with ⟨c', hc', hid⟩
      cases hc'
      exact hid

theorem talk_select_started_first :
    (talkResult [mkTalk 1 true false true true true, mkTalk 2 false false true true true]).selected =
        some 1 ∧
      alternativesShown [mkTalk 1 true false true true true,
        mkTalk 2 false false true true true] = false ∧
      (talkResult [mkTalk 1 true false true true true,
        mkTalk 2 false false true true true]).stateAdvanced = false := by decide

theorem talk_select_two_not_started :
    (talkResult [mkTalk 1 false false true true true,
        mkTalk 2 false false true true true]).selected = some 1 ∧
      alternativesShown [mkTalk 1 false false true true true,
        mkTalk 2 false false true true true] = true := by decide

theorem talk_none :
    selectTalk [] = none ∧ (talkResult []).selected = none ∧ alternativesShown [] = false ∧
      hasTalk [] = false := by decide

theorem talk_hasTalk_readonly :
    hasTalk [mkTalk 1 false false true true true] = true ∧
      (talkResult [mkTalk 1 false false true true true]).stateAdvanced = false ∧
      selectTalk [mkTalk 1 false false true true true] =
        some (mkTalk 1 false false true true true) := by decide

/-! ## quest.bypass_event_gating: full gate and native divergence -/

theorem bypassEventAllowed_iff (c : BypassContext) :
    bypassEventAllowed c = true ↔
      c.npcInQuest = true ∧ c.eventPermitted = true ∧ c.showTalkCandidate = true ∧
        c.personalAllowed = true ∧ c.spawnOwned = true := by
  unfold bypassEventAllowed
  simp [Bool.and_eq_true, and_assoc]

theorem nativeBypassAllowed_iff (npcInQuest isShowQuest canTalk eventPermitted : Bool) :
    nativeBypassAllowed npcInQuest isShowQuest canTalk eventPermitted = true ↔
      npcInQuest = true ∧
        ((isShowQuest = true ∧ canTalk = true) ∨
          (isShowQuest = false ∧ eventPermitted = true)) := by
  unfold nativeBypassAllowed
  cases isShowQuest <;> simp [Bool.and_eq_true, and_assoc]

theorem nativeBypassAllowed_show_quest (npcInQuest canTalk eventPermitted : Bool) :
    nativeBypassAllowed npcInQuest true canTalk eventPermitted =
      (npcInQuest && canTalk) := rfl

theorem nativeBypassAllowed_event (npcInQuest canTalk eventPermitted : Bool) :
    nativeBypassAllowed npcInQuest false canTalk eventPermitted =
      (npcInQuest && eventPermitted) := rfl

theorem nativeBypassAllowed_show_ignores_event (npcInQuest canTalk e1 e2 : Bool) :
    nativeBypassAllowed npcInQuest true canTalk e1 =
      nativeBypassAllowed npcInQuest true canTalk e2 := rfl

theorem nativeBypassAllowed_event_ignores_canTalk (npcInQuest c1 c2 eventPermitted : Bool) :
    nativeBypassAllowed npcInQuest false c1 eventPermitted =
      nativeBypassAllowed npcInQuest false c2 eventPermitted := rfl

theorem bypassCtxFromTalk_show (isStartNpc : Bool) (status : QStatus) (npcBound : Bool)
    (c : BypassContext) :
    (bypassCtxFromTalk isStartNpc status npcBound c).showTalkCandidate =
      showQuestAllowed isStartNpc status npcBound := rfl

theorem bypassEventAllowed_fromTalk_iff (isStartNpc : Bool) (status : QStatus)
    (npcBound : Bool) (c : BypassContext) :
    bypassEventAllowed (bypassCtxFromTalk isStartNpc status npcBound c) = true ↔
      c.npcInQuest = true ∧ c.eventPermitted = true ∧
        showQuestAllowed isStartNpc status npcBound = true ∧
        c.personalAllowed = true ∧ c.spawnOwned = true := by
  unfold bypassCtxFromTalk bypassEventAllowed
  simp [Bool.and_eq_true, and_assoc]

theorem bypassEventAllowed_false_of_npc (c : BypassContext) (h : c.npcInQuest = false) :
    bypassEventAllowed c = false := by simp [bypassEventAllowed, h]

theorem bypassEventAllowed_false_of_event (c : BypassContext) (h : c.eventPermitted = false) :
    bypassEventAllowed c = false := by simp [bypassEventAllowed, h]

theorem bypassEventAllowed_false_of_talk (c : BypassContext) (h : c.showTalkCandidate = false) :
    bypassEventAllowed c = false := by simp [bypassEventAllowed, h]

theorem bypassEventAllowed_false_of_personal (c : BypassContext)
    (h : c.personalAllowed = false) : bypassEventAllowed c = false := by
  simp [bypassEventAllowed, h]

theorem bypassEventAllowed_false_of_spawn (c : BypassContext) (h : c.spawnOwned = false) :
    bypassEventAllowed c = false := by simp [bypassEventAllowed, h]

def bCtxValid : BypassContext :=
  { npcInQuest := true, eventPermitted := true, showTalkCandidate := true,
    personalAllowed := true, spawnOwned := true }

def bCtxForged : BypassContext :=
  { npcInQuest := true, eventPermitted := true, showTalkCandidate := false,
    personalAllowed := true, spawnOwned := true }

def bCtxNpcNotBound : BypassContext :=
  { npcInQuest := false, eventPermitted := true, showTalkCandidate := true,
    personalAllowed := true, spawnOwned := true }

def bCtxEventNotPermitted : BypassContext :=
  { npcInQuest := true, eventPermitted := false, showTalkCandidate := true,
    personalAllowed := true, spawnOwned := true }

def bCtxPersonalDisallowed : BypassContext :=
  { npcInQuest := true, eventPermitted := true, showTalkCandidate := true,
    personalAllowed := false, spawnOwned := true }

def bCtxSpawnNotOwned : BypassContext :=
  { npcInQuest := true, eventPermitted := true, showTalkCandidate := true,
    personalAllowed := true, spawnOwned := false }

theorem bypass_valid_start : bypassEventAllowed bCtxValid = true := by decide

theorem bypass_forged_show_quest_nonstart :
    bypassEventAllowed bCtxForged = false ∧
      nativeBypassAllowed true true true true = true := by
  decide

theorem native_bypass_show_quest_requires_canTalk :
    nativeBypassAllowed true true false true = false := by decide

theorem native_bypass_other_event_requires_eventPermitted :
    nativeBypassAllowed true false true false = false ∧
      nativeBypassAllowed true false true true = true := by decide

theorem native_bypass_npc_not_in_quest :
    nativeBypassAllowed false true true true = false := by decide

theorem bypass_npc_not_bound : bypassEventAllowed bCtxNpcNotBound = false := by decide

theorem bypass_event_not_permitted : bypassEventAllowed bCtxEventNotPermitted = false := by
  decide

theorem bypass_personal_npc_disallowed : bypassEventAllowed bCtxPersonalDisallowed = false := by
  decide

theorem bypass_spawn_not_owned : bypassEventAllowed bCtxSpawnNotOwned = false := by decide

theorem bypassStartAllowed_iff (c : BypassContext) (identity prerequisite : Bool) :
    bypassStartAllowed c identity prerequisite = true ↔
      bypassEventAllowed c = true ∧ identity = true ∧ prerequisite = true := by
  unfold bypassStartAllowed canStart
  simp [Bool.and_eq_true, and_assoc]

theorem bypass_start_requires_gate (c : BypassContext) (identity prerequisite : Bool)
    (h : bypassStartAllowed c identity prerequisite = true) : bypassEventAllowed c = true :=
  ((bypassStartAllowed_iff c identity prerequisite).mp h).1

/-! ## quest.client_journal_condition: full visibility/condition spec -/

theorem journalVisible_iff (q : JournalQuest) :
    journalVisible q = true ↔
      q.status = .started ∧ q.registered = true ∧ q.clientJournal = true := by
  unfold journalVisible
  simp [decide_eq_true_eq, Bool.and_eq_true, and_assoc]

theorem journalVisible_implies_journalEntry (q : JournalQuest)
    (h : journalVisible q = true) : journalEntry q.registered q.clientJournal = true := by
  rw [journalVisible_iff] at h
  simp [journalEntry, h.2.1, h.2.2]

theorem journalCondition_override (q : JournalQuest) (c : Nat)
    (h : q.clientCondition = some c) : journalCondition q = c := by
  unfold journalCondition
  rw [h]
  rfl

theorem journalCondition_default (q : JournalQuest) (h : q.clientCondition = none) :
    journalCondition q = q.condVar := by
  unfold journalCondition
  rw [h]
  rfl

theorem journal_visible :
    journalVisible (mkJournal .started true true none 3) = true ∧
      journalCondition (mkJournal .started true true none 3) = 3 := by decide

theorem journal_forest_hidden :
    journalVisible (mkJournal .started true false none 1) = false ∧
      journalCondition (mkJournal .started true false none 1) = 1 := by decide

theorem journal_secondProf_condition :
    journalVisible (mkJournal .started true true (some 7) 1) = true ∧
      journalCondition (mkJournal .started true true (some 7) 1) = 7 := by decide

theorem journal_unregistered_row_dropped :
    journalVisible (mkJournal .started false true none 1) = false := by decide

theorem journal_not_started :
    journalVisible (mkJournal .created true true none 0) = false ∧
      journalVisible (mkJournal .completed true true none 0) = false := by decide

/-! ## quest.abort_cleanup: full abort transition -/

def abortTestState : AbortState :=
  { status := .started, heldUnequipped := [(123, 2), (456, 1)],
    equippedHeld := [(789, 1)],
    vars := [("cond", "3"), ("other", "x"), ("reward:a", "1"), ("reward:empty", ""),
      ("stage", "1")],
    completions := 2, cashouts := 1 }

theorem isKeptVar_known :
    isKeptVar ("reward:a", "1") = true ∧ isKeptVar ("reward:empty", "") = false ∧
      isKeptVar ("cond", "3") = false ∧ isKeptVar ("other", "x") = false := by decide

theorem abortStep_missing (s : AbortState) :
    (abortStep false true true true s).ok = false ∧
      (abortStep false true true true s).missing = true ∧
      (abortStep false true true true s).taken = [] ∧
      (abortStep false true true true s).state = s ∧
      (abortStep false true true true s).questListSent = true := by
  simp [abortStep]

theorem abortStep_notStarted (s : AbortState) :
    (abortStep true false true true s).ok = false ∧
      (abortStep true false true true s).missing = false ∧
      (abortStep true false true true s).taken = [] ∧
      (abortStep true false true true s).state = s ∧
      (abortStep true false true true s).questListSent = true := by
  simp [abortStep]

theorem abortStep_casFailed (s : AbortState) :
    (abortStep true true false true s).ok = false ∧
      (abortStep true true false true s).actionFailed = true ∧
      (abortStep true true false true s).taken = [] ∧
      (abortStep true true false true s).state = s ∧
      (abortStep true true false true s).questListSent = false := by
  simp [abortStep]

theorem abortStep_success_spec (s : AbortState) (hasCustom : Bool) :
    (abortStep true true true hasCustom s).ok = true ∧
      (abortStep true true true hasCustom s).actionFailed = false ∧
      (abortStep true true true hasCustom s).missing = false ∧
      (abortStep true true true hasCustom s).taken = s.heldUnequipped ∧
      (abortStep true true true hasCustom s).state.status = .created ∧
      (abortStep true true true hasCustom s).state.heldUnequipped = [] ∧
      (abortStep true true true hasCustom s).state.equippedHeld = s.equippedHeld ∧
      (abortStep true true true hasCustom s).questListSent = true := by
  cases hasCustom <;> simp [abortStep]

theorem abortStep_equipped_retained (present started casOk hasCustom : Bool)
    (s : AbortState) :
    (abortStep present started casOk hasCustom s).state.equippedHeld = s.equippedHeld := by
  unfold abortStep
  split
  · split
    · split <;> simp
    · simp
  · simp

theorem abortStep_keeps_receipt (s : AbortState) (k v : String)
    (hk : isRewardKey k = true) (hv : v ≠ "")
    (hmem : (k, v) ∈ s.vars) :
    (k, v) ∈ (abortStep true true true true s).state.vars := by
  unfold abortStep
  simp only [if_true]
  rw [List.mem_filter]
  refine ⟨hmem, ?_⟩
  unfold isKeptVar
  simp [hk, hv]

theorem abortStep_drops_nonReceipt (s : AbortState) (k v : String)
    (hk : isRewardKey k = false) (hmem : (k, v) ∈ s.vars) :
    (k, v) ∉ (abortStep true true true true s).state.vars := by
  intro hin
  unfold abortStep at hin
  simp only [if_true] at hin
  rw [List.mem_filter] at hin
  have h2 := hin.2
  unfold isKeptVar at h2
  simp [hk] at h2

theorem abortStep_drops_emptyReceipt (s : AbortState) (k v : String)
    (hk : isRewardKey k = true) (hv : v = "") (hmem : (k, v) ∈ s.vars) :
    (k, v) ∉ (abortStep true true true true s).state.vars := by
  intro hin
  unfold abortStep at hin
  simp only [if_true] at hin
  rw [List.mem_filter] at hin
  have h2 := hin.2
  unfold isKeptVar at h2
  simp [hk, hv] at h2

theorem abortStep_keeps_counters (s : AbortState) :
    (abortStep true true true true s).state.completions = s.completions ∧
      (abortStep true true true true s).state.cashouts = s.cashouts := by
  simp [abortStep]

theorem abortStep_fallback_clears (s : AbortState) :
    (abortStep true true true false s).state.vars = [] ∧
      (abortStep true true true false s).state.completions = 0 ∧
      (abortStep true true true false s).state.cashouts = 0 ∧
      (abortStep true true true false s).keptVars = [] := by
  simp [abortStep]

theorem abortStep_ok_iff (present started casOk hasCustom : Bool) (s : AbortState) :
    (abortStep present started casOk hasCustom s).ok = true ↔
      present = true ∧ started = true ∧ casOk = true := by
  unfold abortStep
  cases present <;> cases started <;> cases casOk <;> simp

theorem abort_nonstarted_unchanged :
    (abortStep true false true true abortTestState).state = abortTestState ∧
      (abortStep true false true true abortTestState).taken = [] := by decide

theorem abort_cas_fail_unchanged :
    (abortStep true true false true abortTestState).state = abortTestState ∧
      (abortStep true true false true abortTestState).actionFailed = true ∧
      (abortStep true true false true abortTestState).questListSent = false := by decide

theorem abort_keeps_only_nonempty_receipts :
    (abortStep true true true true abortTestState).state.vars = [("reward:a", "1")] ∧
      (abortStep true true true true abortTestState).keptVars = [("reward:a", "1")] ∧
      (abortStep true true true true abortTestState).taken = [(123, 2), (456, 1)] ∧
      (abortStep true true true true abortTestState).state.equippedHeld = [(789, 1)] ∧
      (abortStep true true true true abortTestState).state.status = .created ∧
      (abortStep true true true true abortTestState).keptCompletions = 2 ∧
      (abortStep true true true true abortTestState).keptCashouts = 1 := by decide

theorem abort_fallback_nonzero_counters_cleared :
    (abortStep true true true false abortTestState).state.vars = [] ∧
      (abortStep true true true false abortTestState).keptCompletions = 0 ∧
      (abortStep true true true false abortTestState).keptCashouts = 0 ∧
      (abortStep true true true false abortTestState).taken = [(123, 2), (456, 1)] ∧
      (abortStep true true true false abortTestState).state.equippedHeld = [(789, 1)] := by
  decide

/-! ## quest.quest_spawn_ownership: visibility, despawn timer and radar lifetime -/

theorem spawnDespawned_iff (s : QuestSpawn) (elapsed : Nat) :
    spawnDespawned s elapsed = true ↔
      ∃ d, s.despawnDelay = some d ∧ d ≤ elapsed := by
  unfold spawnDespawned
  cases h : s.despawnDelay with
  | none => simp
  | some d => simp [decide_eq_true_eq]

theorem spawnVisible_iff (s : QuestSpawn) (actor quest : Nat) (staticRespawn : Bool)
    (elapsed : Nat) :
    spawnVisible s actor quest staticRespawn elapsed = true ↔
      staticRespawn = false ∧ s.ownerActor = actor ∧ s.ownerQuest = quest ∧
        spawnDespawned s elapsed = false := by
  unfold spawnVisible questSpawnOwnedBy
  cases h : s.despawnDelay with
  | none => simp [spawnDespawned, and_assoc]
  | some d => simp [spawnDespawned, h, decide_eq_true_eq, and_assoc]

theorem spawn_static_hidden (s : QuestSpawn) (actor quest : Nat) (elapsed : Nat) :
    spawnVisible s actor quest true elapsed = false := by
  simp [spawnVisible]

theorem spawn_despawned_hidden (s : QuestSpawn) (actor quest : Nat) (staticRespawn : Bool)
    (elapsed : Nat) (h : spawnDespawned s elapsed = true) :
    spawnVisible s actor quest staticRespawn elapsed = false := by
  simp [spawnVisible, h]

theorem spawn_despawn_at_delay :
    spawnVisible (makeQuestSpawn 7 501 (some 60000)) 7 501 false 60000 = false ∧
      spawnDespawned (makeQuestSpawn 7 501 (some 60000)) 60000 = true ∧
      spawnVisible (makeQuestSpawn 7 501 (some 60000)) 7 501 false 59999 = true := by
  decide

theorem spawn_owner_only :
    spawnVisible (makeQuestSpawn 7 501 none) 7 501 false 0 = true := by decide

theorem spawn_other_actor_hidden :
    spawnVisible (makeQuestSpawn 7 501 none) 8 501 false 0 = false := by decide

theorem spawn_other_quest_hidden :
    spawnVisible (makeQuestSpawn 7 501 none) 7 503 false 0 = false := by decide

theorem spawn_not_persisted :
    (makeQuestSpawn 7 501 none).persisted = false ∧
      (makeQuestSpawn 7 501 (some 60000)).persisted = false := by decide

theorem radar_session_local :
    radarEntry.radarArmed = true ∧ radarEntry.persisted = false := by decide

/-! ## quest.declarative_requirements: full identity/prerequisite/canTalk spec -/

theorem raceAllowed_iff (race : Nat) (allowedRace : Option Nat) :
    raceAllowed race allowedRace = true ↔ ∀ r, allowedRace = some r → race = r := by
  unfold raceAllowed
  cases allowedRace with
  | none => simp
  | some r => simp [decide_eq_true_eq]

theorem classAllowed_iff (classId : Nat) (allowedClasses : Option (List Nat)) :
    classAllowed classId allowedClasses = true ↔
      ∀ cs, allowedClasses = some cs → classId ∈ cs := by
  unfold classAllowed
  cases allowedClasses with
  | none => simp
  | some cs => simp [decide_eq_true_eq]

theorem racesAllowed_iff (race : Nat) (allowedRaces : List Nat) :
    racesAllowed race allowedRaces = true ↔ allowedRaces = [] ∨ race ∈ allowedRaces := by
  unfold racesAllowed
  by_cases h : allowedRaces = []
  · simp [h]
  · have hne : allowedRaces.isEmpty = false := by
      cases allowedRaces with
      | nil => exact absurd rfl h
      | cons a t => rfl
    simp [hne, h, decide_eq_true_eq]

/-- General identity spec (Rust `identity`): level gate, optional exact race,
optional race list and optional class list. -/
theorem identityOk_iff (level minLevel race classId : Nat) (allowedRace : Option Nat)
    (allowedRaces : List Nat) (allowedClasses : Option (List Nat)) :
    identityOk level minLevel race classId allowedRace allowedRaces allowedClasses = true ↔
      minLevel ≤ level ∧ (∀ r, allowedRace = some r → race = r) ∧
        (allowedRaces = [] ∨ race ∈ allowedRaces) ∧
        (∀ cs, allowedClasses = some cs → classId ∈ cs) := by
  unfold identityOk
  rw [Bool.and_eq_true, Bool.and_eq_true, Bool.and_eq_true, decide_eq_true_eq,
    raceAllowed_iff, racesAllowed_iff, classAllowed_iff]
  constructor
  · intro h
    exact ⟨h.1.1.1, h.1.1.2, h.1.2, h.2⟩
  · intro h
    exact ⟨⟨⟨h.1, h.2.1⟩, h.2.2.1⟩, h.2.2.2⟩

theorem prerequisiteOk_iff (requiredAny heldIds : List Nat) :
    prerequisiteOk requiredAny heldIds = true ↔
      requiredAny = [] ∨ ∃ id, id ∈ requiredAny ∧ id ∈ heldIds := by
  unfold prerequisiteOk
  by_cases h : requiredAny = []
  · simp [h]
  · have hd : decide (requiredAny = []) = false := by simp [h]
    rw [hd]
    simp only [Bool.false_or, List.any_eq_true, decide_eq_true_eq]
    constructor
    · intro ha; exact Or.inr ha
    · intro ha
      rcases ha with hnil | hex
      · exact absurd hnil h
      · exact hex

theorem questStartAllowed_iff (status : QStatus) (identity prerequisite : Bool) :
    questStartAllowed status identity prerequisite = true ↔
      status = .created ∧ identity = true ∧ prerequisite = true := by
  unfold questStartAllowed
  exact canStart_iff status identity prerequisite

theorem canTalkAt_iff (status : QStatus) (identity : Bool) :
    canTalkAt status identity = true ↔
      status = .started ∨ status = .completed ∨ identity = true := by
  unfold canTalkAt
  cases status <;> simp [decide_eq_true_eq]

theorem requirements_vectors :
    identityOk 10 10 0 0 none [] none = true ∧
      identityOk 9 10 0 0 none [] none = false ∧
      identityOk 10 10 1 0 (some 0) [] none = false ∧
      identityOk 10 10 0 0 (some 0) [] none = true ∧
      identityOk 10 10 0 5 none [] (some [5, 6]) = true ∧
      identityOk 10 10 0 4 none [] (some [5, 6]) = false ∧
      identityOk 10 10 1 0 none [1, 2] none = true ∧
      identityOk 10 10 3 0 none [1, 2] none = false ∧
      identityOk 10 10 1 0 (some 1) [1, 2] none = true ∧
      identityOk 10 10 9 0 none [1, 2] none = false ∧
      prerequisiteOk [57] [] = false ∧
      prerequisiteOk [57] [57] = true ∧
      prerequisiteOk [57, 58] [57] = true ∧
      prerequisiteOk [57, 58] [59] = false ∧
      prerequisiteOk [] [] = true := by decide

theorem requirements_gate_vectors :
    questStartAllowed .created true true = true ∧
      questStartAllowed .started true true = false ∧
      questStartAllowed .completed true true = false ∧
      questStartAllowed .created true false = false ∧
      canTalkAt .started true = true ∧
      canTalkAt .completed true = true ∧
      canTalkAt .created true = true ∧
      canTalkAt .created false = false := by decide

theorem requirements_prereq_independent_of_talk :
    questStartAllowed .created true false = false ∧ canTalkAt .created true = true := by decide

theorem canTalkAt_started_completed (identity : Bool) :
    canTalkAt .started identity = true ∧ canTalkAt .completed identity = true := by
  cases identity <;> decide

theorem prerequisiteOk_singleton (id : Nat) (heldIds : List Nat) :
    prerequisiteOk [id] heldIds = true ↔ id ∈ heldIds := by
  rw [prerequisiteOk_iff]
  simp

theorem prerequisiteOk_empty (heldIds : List Nat) : prerequisiteOk [] heldIds = true := by
  rw [prerequisiteOk_iff]
  exact Or.inl rfl

/-! ## quest.declarative_drop_rules: rational roll/clamp/outcome invariants -/

theorem dropRollHits_irrefl (r : Rat) : dropRollHits r r = false := by
  unfold dropRollHits
  simp

theorem dropRollHits_mono_chance {rng c1 c2 : Rat} (h : c1 ≤ c2)
    (hh : dropRollHits rng c1 = true) : dropRollHits rng c2 = true := by
  rw [dropRollHits_iff] at hh ⊢
  grind

theorem dropRollHits_miss_of_ge {rng c : Rat} (h : c ≤ rng) :
    dropRollHits rng c = false := by
  unfold dropRollHits
  have hnot : ¬ rng < c := by grind
  simp [hnot]

theorem dropAmountClamp_zero_amount (cap held : Nat) :
    dropAmountClamp 0 cap held = 0 := by
  unfold dropAmountClamp
  split <;> simp

theorem dropAmountClamp_mono_amount {a1 a2 cap held : Nat} (h : a1 ≤ a2) :
    dropAmountClamp a1 cap held ≤ dropAmountClamp a2 cap held := by
  unfold dropAmountClamp
  by_cases hc : cap ≤ held
  · simp [hc]
  · simp only [hc, if_false]
    by_cases ha2 : a2 ≤ cap - held
    · have hmin1 : min a1 (cap - held) = a1 :=
        show min a1 (cap - held) = a1 from Nat.min_eq_left (Nat.le_trans h ha2)
      have hmin2 : min a2 (cap - held) = a2 :=
        show min a2 (cap - held) = a2 from Nat.min_eq_left ha2
      rw [hmin1, hmin2]
      exact h
    · have hlt : cap - held < a2 := by omega
      have hmin2 : min a2 (cap - held) = cap - held :=
        show min a2 (cap - held) = cap - held from Nat.min_eq_right (Nat.le_of_lt hlt)
      rw [hmin2]
      exact Nat.min_le_right a1 (cap - held)

theorem outcomeSelect_some_lt_length (roll : Rat) (cs : List Rat) (i : Nat)
    (h : outcomeSelect roll cs = some i) : i < cs.length := by
  induction cs generalizing roll i with
  | nil => simp [outcomeSelect] at h
  | cons c rest ih =>
    by_cases hc : roll < c
    · simp [outcomeSelect, hc] at h
      subst h
      simp
    · simp only [outcomeSelect, hc, if_false] at h
      cases hrec : outcomeSelect (roll - c) rest with
      | none => simp [hrec] at h
      | some j =>
        simp only [hrec, Option.map_some, Option.some.injEq] at h
        subst h
        have hj := ih (roll - c) j hrec
        simp only [List.length_cons]
        omega

/-! ## quest.declarative_cashout_bonus: threshold, item/owned/hand-in extras -/

theorem bonusThresholdMet_iff (anyHeld : Bool) (totalHeld bonusAt : Nat) :
    bonusThresholdMet anyHeld totalHeld bonusAt = true ↔
      anyHeld = true ∧ bonusAt ≤ totalHeld := by
  unfold bonusThresholdMet
  simp [decide_eq_true_eq, Bool.and_eq_true]

theorem cashoutWithBonus_eq (unitSum bonus bonusAt totalHeld : Nat) (anyHeld : Bool) :
    cashoutWithBonus unitSum bonus bonusAt totalHeld anyHeld =
      unitSum + (if bonusThresholdMet anyHeld totalHeld bonusAt then bonus else 0) := rfl

theorem cashoutWithBonus_ge_units (unitSum bonus bonusAt totalHeld : Nat) (anyHeld : Bool) :
    unitSum ≤ cashoutWithBonus unitSum bonus bonusAt totalHeld anyHeld := by
  unfold cashoutWithBonus
  split <;> omega

theorem cashout_bonus_known :
    cashoutWithBonus 30 500 2 3 true = 530 ∧
      cashoutWithBonus 10 500 2 1 true = 10 ∧
      cashoutWithBonus 10 500 2 3 false = 10 ∧
      cashoutWithBonus 30 500 2 1 true = 30 := by decide

theorem itemBonusApplies_iff (count threshold andCount andThreshold : Nat) :
    itemBonusApplies count threshold andCount andThreshold = true ↔
      threshold ≤ count ∧ andThreshold ≤ andCount := by
  unfold itemBonusApplies
  simp [decide_eq_true_eq]

theorem itemBonus_known :
    itemBonusApplies 5 5 2 2 = true ∧ itemBonusApplies 4 5 2 2 = false ∧
      itemBonusApplies 5 5 1 2 = false := by decide

theorem ownedBonus_eq (ownedCount bonus : Nat) :
    ownedBonus ownedCount bonus = if 0 < ownedCount then bonus else 0 := rfl

theorem ownedBonus_zero (bonus : Nat) : ownedBonus 0 bonus = 0 := by simp [ownedBonus]

theorem ownedBonus_pos {n bonus : Nat} (h : 0 < n) : ownedBonus n bonus = bonus := by
  unfold ownedBonus
  simp [h]

theorem ownedBonus_known :
    ownedBonus 0 200 = 0 ∧ ownedBonus 1 200 = 200 ∧ ownedBonus 3 200 = 200 := by decide

theorem handInExtraCount_zero (amt : Nat) : handInExtraCount 0 amt = 0 := by
  simp [handInExtraCount]

theorem handInExtraCount_known :
    handInExtraCount 1 1 = 1 ∧ handInExtraCount 5 2 = 2 ∧ handInExtraCount 2 5 = 2 := by decide

/-! ## quest.declarative_reward_choice: authored precedence and per-item Adena -/

theorem authoredExp_iff (authored branch n : Nat) :
    authoredExp authored branch = n ↔
      (authored ≠ 0 ∧ n = authored) ∨ (authored = 0 ∧ n = branch) := by
  unfold authoredExp
  by_cases h : authored ≠ 0
  · simp [h, eq_comm]
  · have h0 : authored = 0 := by omega
    have h' : ¬ authored ≠ 0 := h
    simp [h', h0, eq_comm]

theorem authoredSp_iff (authored branch n : Nat) :
    authoredSp authored branch = n ↔
      (authored ≠ 0 ∧ n = authored) ∨ (authored = 0 ∧ n = branch) := by
  unfold authoredSp
  by_cases h : authored ≠ 0
  · simp [h, eq_comm]
  · have h0 : authored = 0 := by omega
    have h' : ¬ authored ≠ 0 := h
    simp [h', h0, eq_comm]

theorem authored_precedence_known :
    authoredExp 999 100 = 999 ∧ authoredExp 0 100 = 100 ∧
      authoredSp 0 10 = 10 ∧ authoredSp 77 10 = 77 := by decide

theorem ownedCountOf_singleton (itemId count query : Nat) :
    ownedCountOf [(itemId, count)] query = (if itemId = query then count else 0) := by
  unfold ownedCountOf
  simp

theorem ownedCountOf_known :
    ownedCountOf [(100, 3)] 100 = 3 ∧ ownedCountOf [(100, 3)] 200 = 0 := by decide

theorem perItemAdena_nil (owned : List (Nat × Nat)) : perItemAdena owned [] = 0 := rfl

theorem perItemAdena_cons (owned : List (Nat × Nat)) (id unit : Nat)
    (rest : List (Nat × Nat)) :
    perItemAdena owned ((id, unit) :: rest) =
      ownedCountOf owned id * unit + perItemAdena owned rest := rfl

theorem perItemAdena_known :
    perItemAdena [(100, 3)] [(100, 7)] = 21 ∧
      perItemAdena [(100, 3)] [(100, 7), (200, 5)] = 21 ∧
      perItemAdena [] [(100, 7)] = 0 := by decide

theorem rewardChoiceRoll_nonneg {rng : Rat} {tw : Nat} (h : 0 ≤ rng) :
    0 ≤ rewardChoiceRoll rng tw := by
  unfold rewardChoiceRoll
  have hw : (0 : Rat) ≤ (tw : Rat) := Rat.natCast_nonneg
  exact Rat.mul_nonneg h hw

theorem ifOwnedBranch_iff (n : Nat) : ifOwnedBranch n = true ↔ 0 < n := by
  unfold ifOwnedBranch
  simp

/-! ## Strengthened D7 specs: requirement talk pages/start step, abort contents,
    spawn ownership generality and the general reward-choice walk -/

/-- Full talk-page classification (Rust `on_talk`): no page when the NPC is not
in the quest npc list; completed page; started page; Accept only at the start
NPC when allowed; required-items page when identity holds but prerequisites are
missing; otherwise the level/race/class refusal page. -/
theorem talkDecision_spec (npcInQuest npcIsStart : Bool) (status : QStatus)
    (identity prerequisite : Bool) :
    (talkDecision npcInQuest npcIsStart status identity prerequisite = .npcNotInQuest ↔
        npcInQuest = false) ∧
      (talkDecision npcInQuest npcIsStart status identity prerequisite = .completedPage ↔
        npcInQuest = true ∧ status = .completed) ∧
      (talkDecision npcInQuest npcIsStart status identity prerequisite = .startedPage ↔
        npcInQuest = true ∧ status = .started) ∧
      (talkDecision npcInQuest npcIsStart status identity prerequisite = .accept ↔
        npcInQuest = true ∧ status = .created ∧ identity = true ∧
          prerequisite = true ∧ npcIsStart = true) ∧
      (talkDecision npcInQuest npcIsStart status identity prerequisite = .requiredItems ↔
        npcInQuest = true ∧ status = .created ∧ identity = true ∧ prerequisite = false) ∧
      (talkDecision npcInQuest npcIsStart status identity prerequisite = .refusal ↔
        npcInQuest = true ∧ status = .created ∧
          (identity = false ∨ (prerequisite = true ∧ npcIsStart = false))) := by
  cases npcInQuest <;> cases npcIsStart <;> cases status <;> cases identity <;>
    cases prerequisite <;> decide

theorem talkDecision_accept_iff (npcInQuest npcIsStart : Bool) (status : QStatus)
    (identity prerequisite : Bool) :
    talkDecision npcInQuest npcIsStart status identity prerequisite = .accept ↔
      canStart status identity prerequisite = true ∧ npcInQuest = true ∧ npcIsStart = true := by
  rw [canStart_iff]
  constructor
  · intro h
    rcases (talkDecision_spec npcInQuest npcIsStart status identity prerequisite).2.2.2.1.mp h with
      ⟨hn, hs, hi, hp, hst⟩
    exact ⟨⟨hs, hi, hp⟩, hn, hst⟩
  · intro h
    rcases h with ⟨⟨hs, hi, hp⟩, hn, hst⟩
    exact ((talkDecision_spec npcInQuest npcIsStart status identity prerequisite).2.2.2.1).mpr
      ⟨hn, hs, hi, hp, hst⟩

theorem talkDecision_requiredItems_iff (npcInQuest npcIsStart : Bool) (status : QStatus)
    (identity prerequisite : Bool) :
    talkDecision npcInQuest npcIsStart status identity prerequisite = .requiredItems ↔
      npcInQuest = true ∧ status = .created ∧ identity = true ∧ prerequisite = false :=
  (talkDecision_spec npcInQuest npcIsStart status identity prerequisite).2.2.2.2.1

theorem talkDecision_refusal_iff (npcInQuest npcIsStart : Bool) (status : QStatus)
    (identity prerequisite : Bool) :
    talkDecision npcInQuest npcIsStart status identity prerequisite = .refusal ↔
      npcInQuest = true ∧ status = .created ∧
        (identity = false ∨ (prerequisite = true ∧ npcIsStart = false)) :=
  (talkDecision_spec npcInQuest npcIsStart status identity prerequisite).2.2.2.2.2

theorem talkDecision_pages_known :
    talkDecision false true .created true true = .npcNotInQuest ∧
      talkDecision true true .completed false false = .completedPage ∧
      talkDecision true true .started false false = .startedPage ∧
      talkDecision true true .created true true = .accept ∧
      talkDecision true false .created true true = .refusal ∧
      talkDecision true true .created true false = .requiredItems ∧
      talkDecision true true .created false true = .refusal := by decide

theorem startStep_accept_iff (status : QStatus) (identity prerequisite : Bool)
    (items : List (Nat × Nat)) :
    (startStep status identity prerequisite items).accepted = true ↔
      canStart status identity prerequisite = true := by
  constructor
  · intro h
    unfold startStep at h
    by_cases hc : canStart status identity prerequisite = true
    · exact hc
    · simp [hc] at h
  · intro hc
    unfold startStep
    simp [hc]

theorem startStep_accept_iff_spec (status : QStatus) (identity prerequisite : Bool)
    (items : List (Nat × Nat)) :
    (startStep status identity prerequisite items).accepted = true ↔
      status = .created ∧ identity = true ∧ prerequisite = true := by
  rw [startStep_accept_iff, canStart_iff]

theorem startStep_cond_of_accept (status : QStatus) (identity prerequisite : Bool)
    (items : List (Nat × Nat))
    (h : (startStep status identity prerequisite items).accepted = true) :
    (startStep status identity prerequisite items).cond = 1 := by
  have hc : canStart status identity prerequisite = true :=
    (startStep_accept_iff status identity prerequisite items).mp h
  unfold startStep
  simp [hc]

theorem startStep_items_of_accept (status : QStatus) (identity prerequisite : Bool)
    (items : List (Nat × Nat))
    (h : (startStep status identity prerequisite items).accepted = true) :
    (startStep status identity prerequisite items).startItems = items := by
  have hc : canStart status identity prerequisite = true :=
    (startStep_accept_iff status identity prerequisite items).mp h
  unfold startStep
  simp [hc]

theorem startStep_sound_of_accept (status : QStatus) (identity prerequisite : Bool)
    (items : List (Nat × Nat))
    (h : (startStep status identity prerequisite items).accepted = true) :
    (startStep status identity prerequisite items).sound = "ItemSound.quest_accept" := by
  have hc : canStart status identity prerequisite = true :=
    (startStep_accept_iff status identity prerequisite items).mp h
  unfold startStep
  simp [hc]

theorem startStep_refusal_no_items (status : QStatus) (identity prerequisite : Bool)
    (items : List (Nat × Nat))
    (h : (startStep status identity prerequisite items).accepted = false) :
    (startStep status identity prerequisite items).startItems = [] := by
  unfold startStep at h ⊢
  by_cases hc : canStart status identity prerequisite = true
  · simp [hc] at h
  · simp [hc]

theorem startStep_refusal_cond_zero (status : QStatus) (identity prerequisite : Bool)
    (items : List (Nat × Nat))
    (h : (startStep status identity prerequisite items).accepted = false) :
    (startStep status identity prerequisite items).cond = 0 := by
  unfold startStep at h ⊢
  by_cases hc : canStart status identity prerequisite = true
  · simp [hc] at h
  · simp [hc]

theorem startStep_status_of_accept (status : QStatus) (identity prerequisite : Bool)
    (items : List (Nat × Nat))
    (h : (startStep status identity prerequisite items).accepted = true) :
    (startStep status identity prerequisite items).status = .started := by
  have hc : canStart status identity prerequisite = true :=
    (startStep_accept_iff status identity prerequisite items).mp h
  unfold startStep
  simp [hc]

theorem startStep_status_unchanged_of_refusal (status : QStatus) (identity prerequisite : Bool)
    (items : List (Nat × Nat))
    (h : (startStep status identity prerequisite items).accepted = false) :
    (startStep status identity prerequisite items).status = status := by
  unfold startStep at h ⊢
  by_cases hc : canStart status identity prerequisite = true
  · simp [hc] at h
  · simp [hc]

theorem abortStep_success_contents (s : AbortState) (hasCustom : Bool) :
    (abortStep true true true hasCustom s).state.vars =
        (if hasCustom then s.vars.filter isKeptVar else []) ∧
      (abortStep true true true hasCustom s).keptVars =
        (if hasCustom then s.vars.filter isKeptVar else []) ∧
      (abortStep true true true hasCustom s).keptCompletions =
        (if hasCustom then s.completions else 0) ∧
      (abortStep true true true hasCustom s).keptCashouts =
        (if hasCustom then s.cashouts else 0) ∧
      (abortStep true true true hasCustom s).state.completions =
        (if hasCustom then s.completions else 0) ∧
      (abortStep true true true hasCustom s).state.cashouts =
        (if hasCustom then s.cashouts else 0) := by
  cases hasCustom <;> simp [abortStep]

theorem spawn_owner_visible_no_timer (a q elapsed : Nat) :
    spawnVisible (makeQuestSpawn a q none) a q false elapsed = true := by
  simp [spawnVisible, spawnDespawned, makeQuestSpawn, questSpawnOwnedBy]

theorem spawn_owner_visible_timer_iff (a q d elapsed : Nat) :
    spawnVisible (makeQuestSpawn a q (some d)) a q false elapsed = true ↔ elapsed < d := by
  by_cases h : elapsed < d
  · have hnd : ¬ d ≤ elapsed := by omega
    simp [spawnVisible, spawnDespawned, makeQuestSpawn, questSpawnOwnedBy, hnd, h]
  · have hd : d ≤ elapsed := by omega
    simp [spawnVisible, spawnDespawned, makeQuestSpawn, questSpawnOwnedBy, hd, h]

theorem makeQuestSpawn_persisted (a q : Nat) (d : Option Nat) :
    (makeQuestSpawn a q d).persisted = false := rfl

theorem radarEntry_fields :
    radarEntry.radarArmed = true ∧ radarEntry.persisted = false := by
  exact ⟨rfl, rfl⟩

theorem ownedCountOf_nil (query : Nat) : ownedCountOf [] query = 0 := rfl

theorem ownedCountOf_cons_self (itemId count : Nat) (rest : List (Nat × Nat)) :
    ownedCountOf ((itemId, count) :: rest) itemId = count := by
  simp [ownedCountOf]

theorem ownedCountOf_cons_other (itemId count query : Nat) (rest : List (Nat × Nat))
    (h : itemId ≠ query) :
    ownedCountOf ((itemId, count) :: rest) query = ownedCountOf rest query := by
  simp [ownedCountOf, h]

theorem perItemAdena_empty_owned (prices : List (Nat × Nat)) :
    perItemAdena [] prices = 0 := by
  induction prices with
  | nil => rfl
  | cons p rest ih =>
    rcases p with ⟨id, unit⟩
    rw [perItemAdena_cons, ownedCountOf_nil, ih]
    omega

theorem rewardChoiceSelect_cons_lt {r : Rat} {w : Nat} {rest : List Nat}
    (h : r < (w : Rat)) : rewardChoiceSelect r (w :: rest) = 0 := by
  cases rest with
  | nil => simp [rewardChoiceSelect]
  | cons w2 rest2 => simp [rewardChoiceSelect, h]

theorem rewardChoiceSelect_cons_ge {r : Rat} {w : Nat} {rest : List Nat}
    (h : (w : Rat) ≤ r) (hrest : rest ≠ []) :
    rewardChoiceSelect r (w :: rest) = 1 + rewardChoiceSelect (r - (w : Rat)) rest := by
  cases rest with
  | nil => exact absurd rfl hrest
  | cons w2 rest2 =>
    have hnot : ¬ r < (w : Rat) := by grind
    simp [rewardChoiceSelect, hnot]

/-- General choice-walk spec: when the roll lies in the cumulative interval of
index `i` (`prefix(i) <= r < prefix(i+1)`), the walk selects `i`. Together with
`rewardChoiceSelect_cons_lt/ge` this is the exact subtract-until-negative rule
with last-choice fallback. -/
theorem rewardChoiceSelect_spec {r : Rat} {ws : List Nat} {i : Nat}
    (hr0 : 0 ≤ r) (hi : i < ws.length)
    (hlo : (((ws.take i).sum : Nat) : Rat) ≤ r)
    (hhi : r < (((ws.take (i + 1)).sum : Nat) : Rat)) :
    rewardChoiceSelect r ws = i := by
  induction ws generalizing r i with
  | nil => simp at hi
  | cons w rest ih =>
    cases i with
    | zero =>
      have htake : (w :: rest).take 1 = [w] := by simp
      have hw : r < (w : Rat) := by
        have hh := hhi
        rw [htake] at hh
        simpa using hh
      exact rewardChoiceSelect_cons_lt hw
    | succ i' =>
      have hi' : i' < rest.length := by simp at hi; omega
      have hrest : rest ≠ [] := by intro h; subst h; simp at hi'
      simp only [List.take_succ_cons, List.sum_cons] at hlo hhi
      have hw : (w : Rat) ≤ r := by
        have hsum0 : (0 : Rat) ≤ (((rest.take i').sum : Nat) : Rat) := Rat.natCast_nonneg
        grind
      have hrw : 0 ≤ r - (w : Rat) := by grind
      have hlo' : (((rest.take i').sum : Nat) : Rat) ≤ r - (w : Rat) := by grind
      have hhi' : r - (w : Rat) < (((rest.take (i' + 1)).sum : Nat) : Rat) := by grind
      rw [rewardChoiceSelect_cons_ge hw hrest, ih hrw hi' hlo' hhi']
      omega

/-- Last-choice fallback: when the roll reaches or exceeds the sum of all but
the last weight, the walk returns the final index. -/
theorem rewardChoiceSelect_fallback (r : Rat) (ws : List Nat) (h : ws ≠ [])
    (hr : 0 ≤ r)
    (hge : (((ws.take (ws.length - 1)).sum : Nat) : Rat) ≤ r) :
    rewardChoiceSelect r ws = ws.length - 1 := by
  induction ws generalizing r with
  | nil => exact absurd rfl h
  | cons w rest ih =>
    cases rest with
    | nil => simp [rewardChoiceSelect]
    | cons w2 rest2 =>
      have hlen : (w :: w2 :: rest2).length - 1 = (w2 :: rest2).length := by simp
      have hge' := hge
      rw [hlen] at hge'
      have htake : (w :: w2 :: rest2).take ((w2 :: rest2).length) =
          w :: (w2 :: rest2).take ((w2 :: rest2).length - 1) := by
        cases rest2 with
        | nil => simp
        | cons w3 rest3 => simp [List.take_succ_cons]
      rw [htake, List.sum_cons] at hge'
      have hw : (w : Rat) ≤ r := by
        have hsum0 : (0 : Rat) ≤ (((w2 :: rest2).take ((w2 :: rest2).length - 1)).sum : Nat) :=
          Rat.natCast_nonneg
        grind
      have hrw : 0 ≤ r - (w : Rat) := by grind
      have hge'' : ((((w2 :: rest2).take ((w2 :: rest2).length - 1)).sum : Nat) : Rat) ≤
          r - (w : Rat) := by grind
      have hdef : rewardChoiceSelect r (w :: w2 :: rest2) =
          if r < (w : Rat) then 0 else 1 + rewardChoiceSelect (r - (w : Rat)) (w2 :: rest2) := rfl
      rw [hdef]
      have hnot : ¬ r < (w : Rat) := by grind
      rw [if_neg hnot, ih (r - (w : Rat)) (by simp) hrw hge'']
      simp only [List.length_cons]
      omega

/-! ## NPC dialog routing proofs (quest.talk_selection extension) -/

theorem directTalk_warehouse_always_warehouse (f : NpcDialogFacts)
    (hw : f.service.isWarehouse = true) (hc : f.click = .directTalk) :
    routeNpcDialog f = .warehouse f.npcHandlesQuest := by
  simp [routeNpcDialog, hc, hw]

theorem directTalk_nonWarehouse_service_defaultGreeting (f : NpcDialogFacts)
    (hs : hasPrimaryService f.service = true)
    (hnw : f.service.isWarehouse = false)
    (hc : f.click = .directTalk) :
    routeNpcDialog f = .defaultGreeting f.npcHandlesQuest := by
  simp [routeNpcDialog, hc, hnw, hs]

theorem directTalk_service_never_quest (f : NpcDialogFacts)
    (hs : hasPrimaryService f.service = true)
    (hc : f.click = .directTalk) :
    routeNpcDialog f ≠ .questDirect ∧ routeNpcDialog f ≠ .noQuestRefusal := by
  cases hw : f.service.isWarehouse with
  | true => simp [routeNpcDialog, hc, hw]
  | false => simp [routeNpcDialog, hc, hw, hs]

theorem directTalk_noEligibleQuest_never_questOrRefusal (f : NpcDialogFacts)
    (hc : f.click = .directTalk)
    (hq : f.hasQuestDialog = false) :
    routeNpcDialog f ≠ .questDirect ∧ routeNpcDialog f ≠ .noQuestRefusal := by
  simp only [routeNpcDialog, hc, hq, Bool.and_false]
  split
  · constructor <;> simp
  · split <;> constructor <;> simp

theorem directTalk_nonService_noEligibleQuest_defaultGreeting (f : NpcDialogFacts)
    (hns : hasPrimaryService f.service = false)
    (hc : f.click = .directTalk)
    (hq : f.hasQuestDialog = false) :
    routeNpcDialog f = .defaultGreeting f.npcHandlesQuest := by
  have hnw : f.service.isWarehouse = false := by
    cases hw : f.service.isWarehouse with
    | false => rfl
    | true => simp [hasPrimaryService, hw] at hns
  simp [routeNpcDialog, hc, hnw, hns, hq]

theorem directTalk_never_noQuestRefusal (f : NpcDialogFacts)
    (hc : f.click = .directTalk) :
    routeNpcDialog f ≠ .noQuestRefusal := by
  simp only [routeNpcDialog, hc]
  split
  · simp
  · split
    · simp
    · split <;> simp

theorem questLink_noEligibleQuest_noQuestRefusal (f : NpcDialogFacts)
    (hc : f.click = .questLink)
    (hq : f.hasQuestDialog = false) :
    routeNpcDialog f = .noQuestRefusal := by
  simp [routeNpcDialog, hc, hq]

theorem questLink_unhandledNpc_noQuestRefusal (f : NpcDialogFacts)
    (hc : f.click = .questLink)
    (hn : f.npcHandlesQuest = false) :
    routeNpcDialog f = .noQuestRefusal := by
  simp [routeNpcDialog, hc, hn]

theorem questLink_eligibleQuest_questDirect (f : NpcDialogFacts)
    (hc : f.click = .questLink)
    (hn : f.npcHandlesQuest = true)
    (hq : f.hasQuestDialog = true) :
    routeNpcDialog f = .questDirect := by
  simp [routeNpcDialog, hc, hn, hq]

end C4Spec.Proofs.QuestRuntime
