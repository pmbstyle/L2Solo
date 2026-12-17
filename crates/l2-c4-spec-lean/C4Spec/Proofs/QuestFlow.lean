import C4Spec.QuestFlow
import C4Spec.Proofs.QuestRuntime
import C4Spec.Proofs.DataSchema

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.QuestFlow

open C4Spec.QuestFlow C4Spec.QuestRuntime C4Spec.Eligibility C4Spec.Proofs.DataSchema

/-! Clean-room proofs for the D7 quest-flow/dispatch rules. Every theorem is
audited in `C4Spec/CheckAxioms.lean`. -/

/-! ## quest.registry_activation -/

theorem handlesNpc_iff (entries : List QuestEntry) (npc : Nat) :
    handlesNpc entries npc = true ↔
      ∃ q, q ∈ entries ∧ q.disabled = false ∧ q.registered = true ∧ npc ∈ q.npcs := by
  unfold handlesNpc
  rw [List.any_eq_true]
  constructor
  · intro h
    rcases h with ⟨q, hq, htrue⟩
    simp only [QuestEntry.dispatchable, QuestEntry.active, Bool.and_eq_true,
      decide_eq_true_eq] at htrue
    exact ⟨q, hq, by simpa using htrue.1.1, htrue.1.2, htrue.2⟩
  · intro h
    rcases h with ⟨q, hq, hdis, hreg, hmem⟩
    refine ⟨q, hq, ?_⟩
    simp only [QuestEntry.dispatchable, QuestEntry.active, Bool.and_eq_true,
      decide_eq_true_eq]
    exact ⟨⟨by simp [hdis], hreg⟩, hmem⟩

theorem handlesNpc_requires_registered (entries : List QuestEntry) (npc : Nat)
    (h : handlesNpc entries npc = true) :
    ∃ q, q ∈ entries ∧ q.registered = true := by
  rcases (handlesNpc_iff entries npc).mp h with ⟨q, hq, _, hreg, _⟩
  exact ⟨q, hq, hreg⟩

theorem disabled_entry_not_handling (q : QuestEntry) (npc : Nat)
    (hdis : q.disabled = true) (h : handlesNpc [q] npc = true) : False := by
  rcases (handlesNpc_iff [q] npc).mp h with ⟨q', hq', hd, _, _⟩
  simp only [List.mem_singleton] at hq'
  subst hq'
  rw [hdis] at hd
  simp at hd

theorem mem_activeEntries_iff (entries : List QuestEntry) (q : QuestEntry) :
    q ∈ activeEntries entries ↔ q ∈ entries ∧ q.disabled = false := by
  unfold activeEntries QuestEntry.active
  rw [List.mem_filter]
  constructor
  · intro h
    exact ⟨h.1, by simpa using h.2⟩
  · intro h
    exact ⟨h.1, by simp [h.2]⟩

theorem native_handlesNpc_iff (entries : List QuestEntry) (npc : Nat) :
    handlesNpc (nativeRegistry entries) npc = true ↔
      ∃ q, q ∈ entries ∧ q.disabled = false ∧ isDeclarativeFamily q.family = true ∧
        npc ∈ q.npcs := by
  unfold handlesNpc nativeRegistry
  rw [List.any_eq_true]
  constructor
  · intro h
    rcases h with ⟨q', hq', htrue⟩
    rw [List.mem_map] at hq'
    rcases hq' with ⟨q, hq, rfl⟩
    simp only [QuestEntry.dispatchable, QuestEntry.active, Bool.and_eq_true,
      decide_eq_true_eq] at htrue
    exact ⟨q, hq, by simpa using htrue.1.1, htrue.1.2, htrue.2⟩
  · intro h
    rcases h with ⟨q, hq, hdis, hfam, hmem⟩
    refine ⟨{ q with registered := isDeclarativeFamily q.family }, ?_, ?_⟩
    · rw [List.mem_map]
      exact ⟨q, hq, rfl⟩
    · simp only [QuestEntry.dispatchable, QuestEntry.active, Bool.and_eq_true,
        decide_eq_true_eq]
      exact ⟨⟨by simp [hdis], hfam⟩, hmem⟩

theorem native_handlesNpc_nonDeclarative_hidden (entries : List QuestEntry) (npc : Nat)
    (h : ∀ q, q ∈ entries → npc ∈ q.npcs → isDeclarativeFamily q.family = false) :
    handlesNpc (nativeRegistry entries) npc = false := by
  cases hh : handlesNpc (nativeRegistry entries) npc with
  | false => rfl
  | true =>
    rcases (native_handlesNpc_iff entries npc).mp hh with ⟨q, hq, _, hfam, hmem⟩
    have hf := h q hq hmem
    rw [hf] at hfam
    simp at hfam

theorem censusConsistent_iff (defined disabled active registered unregistered : Nat) :
    censusConsistent defined disabled active registered unregistered ↔
      defined - disabled = active ∧ active - registered = unregistered := Iff.rfl

theorem registry_counts_audit :
    familyDefinedCounts.sum = 180 ∧ familyActiveCounts.sum = 164 ∧
      41 + 123 = 164 ∧
      familyDefinedCounts.length = 9 ∧ familyActiveCounts.length = 9 ∧
      82 - 16 = 66 := by decide

theorem registry_census_consistent : censusConsistent 180 16 164 41 123 := by
  unfold censusConsistent
  decide

/-! ## quest.family_runtime_adapters -/

theorem contextComplete_iff (a : AdapterSpec) :
    contextComplete a = true ↔ ∀ f, f ∈ a.requiredFields → f ∈ a.suppliedFields := by
  unfold contextComplete
  rw [List.all_eq_true]
  simp [decide_eq_true_eq]

theorem actionComplete_iff (a : AdapterSpec) :
    actionComplete a = true ↔ ∀ x, x ∈ a.actions → x ∈ a.mappedActions := by
  unfold actionComplete
  rw [List.all_eq_true]
  simp [decide_eq_true_eq]

theorem adapterTotal_iff (a : AdapterSpec) :
    adapterTotal a = true ↔
      (∀ f, f ∈ a.requiredFields → f ∈ a.suppliedFields) ∧
        (∀ x, x ∈ a.actions → x ∈ a.mappedActions) := by
  unfold adapterTotal
  simp only [Bool.and_eq_true, contextComplete_iff, actionComplete_iff]

theorem adapterTotal_false_of_missing_field (a : AdapterSpec) (f : String)
    (hf : f ∈ a.requiredFields) (hmiss : f ∉ a.suppliedFields) :
    adapterTotal a = false := by
  cases h : adapterTotal a with
  | false => rfl
  | true =>
    have hc := (adapterTotal_iff a).mp h
    exact absurd (hc.1 f hf) hmiss

theorem adapterTotal_false_of_unmapped_action (a : AdapterSpec) (x : String)
    (hx : x ∈ a.actions) (hmiss : x ∉ a.mappedActions) :
    adapterTotal a = false := by
  cases h : adapterTotal a with
  | false => rfl
  | true =>
    have hc := (adapterTotal_iff a).mp h
    exact absurd (hc.2 x hx) hmiss

theorem nonDeclarativeAdapters_count : nonDeclarativeAdapters.length = 6 := by decide

theorem nonDeclarativeAdapters_incomplete :
    nonDeclarativeAdapters.all (fun a => !adapterTotal a) = true := by decide

theorem nonDeclarativeAdapters_no_host :
    nonDeclarativeAdapters.all (fun a => a.hostAdapterPresent == false) = true := by decide

theorem nonDeclarativeAdapters_required_fields :
    (nonDeclarativeAdapters.map (fun a => a.requiredFields.length)).sum = 33 ∧
      nonDeclarativeAdapters.map (fun a => a.requiredFields.length) =
        [4, 7, 10, 4, 4, 4] := by decide

theorem nonDeclarativeAdapters_spec (a : AdapterSpec) (ha : a ∈ nonDeclarativeAdapters) :
    adapterTotal a = false ∧ a.hostAdapterPresent = false := by
  have h1 := List.all_eq_true.mp nonDeclarativeAdapters_incomplete a ha
  have h2 := List.all_eq_true.mp nonDeclarativeAdapters_no_host a ha
  exact ⟨by simpa using h1, by simpa using h2⟩

/-! ## quest.hook_dispatch -/

theorem killOk_iff (f : HookFacts) :
    killOk f = true ↔
      f.killerLiving = true ∧ f.actorIsOwner = true ∧ f.spawnOwnerMatches = true ∧
        f.bot = false ∧
        (f.partyEligible = false ∨ (f.distance ≤ 2500 ∧ f.zDiff.natAbs ≤ 400)) := by
  unfold killOk
  simp [decide_eq_true_eq]

theorem attackOk_iff (f : HookFacts) :
    attackOk f = true ↔ f.resolvedDamageBeforeDeath = true ∧
      f.foreignAttackerRedirected = true := by
  unfold attackOk
  simp [decide_eq_true_eq]

theorem skillSeeOk_iff (f : HookFacts) :
    skillSeeOk f = true ↔
      f.landedSpoil = true ∧ f.targetAlive = true ∧ f.sourceIsActor = true := by
  unfold skillSeeOk
  simp [decide_eq_true_eq]

theorem summonDeathOk_iff (f : HookFacts) :
    summonDeathOk f = true ↔ f.ownerActiveQuest = true := by
  unfold summonDeathOk
  simp [decide_eq_true_eq]

theorem hookEligible_kill_iff (f : HookFacts) :
    hookEligible .kill f = true ↔ f.started = true ∧ killOk f = true := by
  simp [hookEligible, Bool.and_eq_true]

theorem hookEligible_partyKill_iff (f : HookFacts) :
    hookEligible .partyKill f = true ↔
      f.started = true ∧ killOk f = true ∧ f.partyEligible = true := by
  simp [hookEligible, Bool.and_eq_true, and_assoc]

theorem hookEligible_attack_iff (f : HookFacts) :
    hookEligible .attack f = true ↔ f.started = true ∧ attackOk f = true := by
  simp [hookEligible, Bool.and_eq_true]

theorem hookEligible_skillSee_iff (f : HookFacts) :
    hookEligible .skillSee f = true ↔ f.started = true ∧ skillSeeOk f = true := by
  simp [hookEligible, Bool.and_eq_true]

theorem hookEligible_summonDeath_iff (f : HookFacts) :
    hookEligible .summonDeath f = true ↔
      f.started = true ∧ summonDeathOk f = true := by
  simp [hookEligible, Bool.and_eq_true]

theorem hookEligible_requires_started (k : HookKind) (f : HookFacts)
    (h : hookEligible k f = true) : f.started = true := by
  cases k with
  | kill => exact ((hookEligible_kill_iff f).mp h).1
  | partyKill => exact ((hookEligible_partyKill_iff f).mp h).1
  | attack => exact ((hookEligible_attack_iff f).mp h).1
  | skillSee => exact ((hookEligible_skillSee_iff f).mp h).1
  | summonDeath => exact ((hookEligible_summonDeath_iff f).mp h).1

theorem hookOrder_strict :
    hookOrder .kill < hookOrder .partyKill ∧ hookOrder .partyKill < hookOrder .attack ∧
      hookOrder .attack < hookOrder .skillSee ∧ hookOrder .skillSee < hookOrder .summonDeath := by
  decide

theorem hookOrder_injective (a b : HookKind) (h : hookOrder a = hookOrder b) : a = b := by
  cases a <;> cases b <;> simp [hookOrder] at h ⊢

theorem dispatchOrder_audit :
    dispatchOrder = [.kill, .partyKill, .attack, .skillSee, .summonDeath] ∧
      dispatchOrder.length = 5 ∧ dispatchOrder.Nodup ∧
      dispatchOrder.map hookOrder = [0, 1, 2, 3, 4] := by decide

theorem hookKill_partyTooFar :
    hookEligible .kill (killFacts true true true true true false 2501 0) = false := by decide

theorem hookKill_partyAtRange :
    hookEligible .kill (killFacts true true true true true false 2500 0) = true := by decide

theorem hookKill_partyZOut :
    hookEligible .kill (killFacts true true true true true false 100 401) = false := by decide

theorem hookKill_partyAtZBoundary :
    hookEligible .kill (killFacts true true true true true false 100 400) = true := by decide

theorem hookKill_botExcluded :
    hookEligible .kill (killFacts true true true true true true 0 0) = false := by decide

theorem hookKill_unstarted :
    hookEligible .kill (killFacts false true true true false false 0 0) = false := by decide

theorem hookKill_ownerOnly :
    hookEligible .kill (killFacts true true true true false false 0 0) = true := by decide

theorem hookKill_solo_range_independent (distance : Nat) (zDiff : Int) :
    hookEligible .kill (killFacts true true true true false false distance zDiff) = true := by
  simp [hookEligible, killOk, killFacts, decide_eq_true_eq]

theorem hookKill_notOwner :
    hookEligible .kill (killFacts true true false true false false 0 0) = false := by decide

theorem hookKill_spawnOwnerMismatch :
    hookEligible .kill (killFacts true true true false false false 0 0) = false := by decide

theorem hookAttack_requires_predeath_resolution (f : HookFacts)
    (h : hookEligible .attack f = true) : f.resolvedDamageBeforeDeath = true := by
  rcases ((hookEligible_attack_iff f).mp h).2 with h1
  exact ((attackOk_iff f).mp h1).1

theorem hookAttack_before_death_ok :
    hookEligible .attack
      { (killFacts true true true true false false 0 0) with
        resolvedDamageBeforeDeath := true, foreignAttackerRedirected := true } = true := by
  decide

theorem hookSkillSee_spoil_ok :
    hookEligible .skillSee
      { (killFacts true true true true false false 0 0) with
        landedSpoil := true, targetAlive := true, sourceIsActor := true } = true := by decide

theorem hookSkillSee_dead_target :
    hookEligible .skillSee
      { (killFacts true true true true false false 0 0) with
        landedSpoil := true, targetAlive := false, sourceIsActor := true } = false := by decide

theorem hookSkillSee_unstarted :
    hookEligible .skillSee
      { (killFacts false true true true false false 0 0) with
        landedSpoil := true, targetAlive := true, sourceIsActor := true } = false := by decide

theorem hookSummonDeath_ok :
    hookEligible .summonDeath
      { (killFacts true true true true false false 0 0) with ownerActiveQuest := true } = true := by
  decide

theorem hookSummonDeath_no_quest :
    hookEligible .summonDeath
      { (killFacts true true true true false false 0 0) with ownerActiveQuest := false } = false := by
  decide

theorem hook_partyKillCredit_recipient_iff (rewarded requires : Bool) :
    partyKillCreditRecipient rewarded requires = true ↔
      rewarded = true ∨ requires = false := by
  unfold partyKillCreditRecipient
  cases rewarded <;> cases requires <;> decide

/-! ## quest.first_profession_transfer -/

theorem firstProfessionEligible_iff (i : TransferInput) :
    firstProfessionEligible i = true ↔
      20 ≤ i.level ∧ i.targetInFirstProfessionMap = true := by
  unfold firstProfessionEligible
  simp [decide_eq_true_eq]

theorem firstProfessionTransfer_transferred_iff (i : TransferInput) :
    (firstProfessionTransfer i).transferred = true ↔
      20 ≤ i.level ∧ i.targetInFirstProfessionMap = true ∧ i.persistenceOk = true := by
  unfold firstProfessionTransfer
  simp [firstProfessionEligible, decide_eq_true_eq, Bool.and_eq_true, and_assoc]

theorem firstProfessionTransfer_failure_class (i : TransferInput)
    (h : (firstProfessionTransfer i).transferred = false) :
    (firstProfessionTransfer i).finalClassId = i.currentClassId := by
  simp only [firstProfessionTransfer] at h ⊢
  simp [h]

theorem firstProfessionTransfer_failure_not_committed (i : TransferInput)
    (h : (firstProfessionTransfer i).transferred = false) :
    (firstProfessionTransfer i).questCompletionCommitted = false ∧
      (firstProfessionTransfer i).refreshAfterTransfer = false := by
  simp only [firstProfessionTransfer] at h ⊢
  simp [h]

theorem firstProfessionTransfer_spec (i : TransferInput) :
    ((firstProfessionTransfer i).transferred = true ∧
        (firstProfessionTransfer i).questCompletionCommitted = true ∧
        (firstProfessionTransfer i).refreshAfterTransfer = true ∧
        (firstProfessionTransfer i).finalClassId = i.targetClassId ∧
        (firstProfessionTransfer i).oldClassRestoredOnFailure = false) ∨
      ((firstProfessionTransfer i).transferred = false ∧
        (firstProfessionTransfer i).questCompletionCommitted = false ∧
        (firstProfessionTransfer i).refreshAfterTransfer = false ∧
        (firstProfessionTransfer i).finalClassId = i.currentClassId) := by
  unfold firstProfessionTransfer firstProfessionEligible
  by_cases h1 : 20 ≤ i.level <;> by_cases h2 : i.targetInFirstProfessionMap <;>
    by_cases h3 : i.persistenceOk <;> simp [h1, h2, h3]

theorem firstProfessionTransfer_ok :
    (firstProfessionTransfer
      { currentClassId := 0, targetClassId := 1, level := 20,
        targetInFirstProfessionMap := true, persistenceOk := true }).transferred = true := by
  decide

theorem firstProfessionTransfer_level19 :
    (firstProfessionTransfer
      { currentClassId := 0, targetClassId := 1, level := 19,
        targetInFirstProfessionMap := true, persistenceOk := true }).transferred = false := by
  decide

theorem firstProfessionTransfer_wrongPath :
    (firstProfessionTransfer
      { currentClassId := 0, targetClassId := 99, level := 20,
        targetInFirstProfessionMap := false, persistenceOk := true }).transferred = false := by
  decide

theorem firstProfessionTransfer_persistenceFails :
    (firstProfessionTransfer
      { currentClassId := 0, targetClassId := 1, level := 20,
        targetInFirstProfessionMap := true, persistenceOk := false }).transferred = false ∧
      (firstProfessionTransfer
      { currentClassId := 0, targetClassId := 1, level := 20,
        targetInFirstProfessionMap := true, persistenceOk := false }).oldClassRestoredOnFailure = true ∧
      (firstProfessionTransfer
      { currentClassId := 0, targetClassId := 1, level := 20,
        targetInFirstProfessionMap := true, persistenceOk := false }).finalClassId = 0 := by
  decide

theorem firstProfessionTransfer_level_boundary :
    (firstProfessionEligible
      { currentClassId := 0, targetClassId := 1, level := 20,
        targetInFirstProfessionMap := true, persistenceOk := true }) = true ∧
      (firstProfessionEligible
      { currentClassId := 0, targetClassId := 1, level := 19,
        targetInFirstProfessionMap := true, persistenceOk := true }) = false := by
  decide

/-! ## quest.declarative_deliver_gather -/

theorem getItem_setItem_same (held : Nat → Nat) (id v : Nat) :
    getItem (setItem held id v) id = v := by
  simp [getItem, setItem]

theorem getItem_setItem_other (held : Nat → Nat) (id v x : Nat) (h : x ≠ id) :
    getItem (setItem held id v) x = held x := by
  simp [getItem, setItem, h]

theorem getItem_addItem_same (held : Nat → Nat) (id inc : Nat) :
    getItem (addItem held id inc) id = held id + inc := by
  simp [getItem, addItem]

theorem getItem_addItem_other (held : Nat → Nat) (id inc x : Nat) (h : x ≠ id) :
    getItem (addItem held id inc) x = held x := by
  simp [getItem, addItem, h]

theorem takeAll_nil (held : Nat → Nat) : takeAll held [] = some held := rfl

theorem takeAll_cons_ok (held : Nat → Nat) (id amt : Nat) (rest : List (Nat × Nat))
    (h : amt ≤ held id) :
    takeAll held ((id, amt) :: rest) = takeAll (setItem held id (held id - amt)) rest := by
  have hnot : ¬ held id < amt := by omega
  simp [takeAll, hnot]

theorem takeAll_cons_fail (held : Nat → Nat) (id amt : Nat) (rest : List (Nat × Nat))
    (h : held id < amt) : takeAll held ((id, amt) :: rest) = none := by
  simp [takeAll, h]

theorem takeAll_single_ok (held : Nat → Nat) (id amt : Nat) (h : amt ≤ held id) :
    takeAll held [(id, amt)] = some (setItem held id (held id - amt)) := by
  rw [takeAll_cons_ok held id amt [] h]
  rfl

theorem takeAll_single_fail (held : Nat → Nat) (id amt : Nat) (h : held id < amt) :
    takeAll held [(id, amt)] = none :=
  takeAll_cons_fail held id amt [] h

theorem takeAll_some_no_increase (held : Nat → Nat) (takes : List (Nat × Nat))
    (h : Nat → Nat) (hh : takeAll held takes = some h) : ∀ x, h x ≤ held x := by
  induction takes generalizing held with
  | nil =>
    simp [takeAll] at hh
    subst hh
    intro x
    exact Nat.le_refl _
  | cons p rest ih =>
    rcases p with ⟨id, amt⟩
    by_cases hlt : held id < amt
    · simp [takeAll, hlt] at hh
    · have hge : amt ≤ held id := by omega
      rw [takeAll_cons_ok held id amt rest hge] at hh
      have hrec := ih (setItem held id (held id - amt)) hh
      intro x
      have h1 := hrec x
      have h2 : setItem held id (held id - amt) x ≤ held x := by
        unfold setItem
        by_cases hx : x = id
        · simp [hx]
        · simp [hx]
      exact Nat.le_trans h1 h2

theorem takeAll_some_same_off (held : Nat → Nat) (takes : List (Nat × Nat))
    (h : Nat → Nat) (hh : takeAll held takes = some h) (id : Nat)
    (hnot : id ∉ takes.map Prod.fst) : h id = held id := by
  induction takes generalizing held with
  | nil =>
    simp [takeAll] at hh
    subst hh
    rfl
  | cons p rest ih =>
    rcases p with ⟨tid, amt⟩
    simp only [List.map_cons, List.mem_cons, not_or] at hnot
    by_cases hlt : held tid < amt
    · simp [takeAll, hlt] at hh
    · have hge : amt ≤ held tid := by omega
      rw [takeAll_cons_ok held tid amt rest hge] at hh
      have hrec := ih (setItem held tid (held tid - amt)) hh hnot.2
      rw [hrec]
      have hne : id ≠ tid := fun h' => hnot.1 h'
      exact getItem_setItem_other held tid (held tid - amt) id hne

theorem giveAll_nil (held : Nat → Nat) : giveAll held [] = held := rfl

theorem giveAll_cons (held : Nat → Nat) (id amt : Nat) (rest : List (Nat × Nat)) :
    giveAll held ((id, amt) :: rest) = giveAll (addItem held id amt) rest := rfl

theorem getItem_giveAll_ge (held : Nat → Nat) (gives : List (Nat × Nat)) (id : Nat) :
    held id ≤ getItem (giveAll held gives) id := by
  induction gives generalizing held with
  | nil => simp [giveAll, getItem]
  | cons p rest ih =>
    rcases p with ⟨gid, amt⟩
    rw [giveAll_cons]
    have h1 : held id ≤ getItem (addItem held gid amt) id := by
      unfold getItem addItem
      by_cases hx : id = gid
      · simp [hx]
      · simp [hx]
    exact Nat.le_trans h1 (ih (addItem held gid amt))

theorem getItem_giveAll_single (held : Nat → Nat) (item amt : Nat) :
    getItem (giveAll held [(item, amt)]) item = held item + amt := by
  simp [giveAll, getItem, addItem]

theorem giveAll_same_off (held : Nat → Nat) (gives : List (Nat × Nat)) (id : Nat)
    (hnot : id ∉ gives.map Prod.fst) : getItem (giveAll held gives) id = held id := by
  induction gives generalizing held with
  | nil => rfl
  | cons p rest ih =>
    rcases p with ⟨gid, amt⟩
    simp only [List.map_cons, List.mem_cons, not_or] at hnot
    have hne : id ≠ gid := fun h' => hnot.1 h'
    rw [giveAll_cons]
    rw [ih (addItem held gid amt) hnot.2]
    exact getItem_addItem_other held gid amt id hne

theorem deliverNonFinish_ok (held : Nat → Nat) (takes gives : List (Nat × Nat))
    (h : Nat → Nat) (ht : takeAll held takes = some h) :
    deliverNonFinish held takes gives = some (giveAll h gives) := by
  unfold deliverNonFinish
  rw [ht]
  rfl

theorem deliverNonFinish_none (held : Nat → Nat) (takes gives : List (Nat × Nat))
    (ht : takeAll held takes = none) :
    deliverNonFinish held takes gives = none := by
  unfold deliverNonFinish
  rw [ht]
  rfl

theorem deliverNonFinish_ok_iff (held : Nat → Nat) (takes gives : List (Nat × Nat))
    (h' : Nat → Nat) :
    deliverNonFinish held takes gives = some h' ↔
      ∃ h, takeAll held takes = some h ∧ h' = giveAll h gives := by
  unfold deliverNonFinish
  cases ht : takeAll held takes with
  | none => simp [ht]
  | some h =>
    simp only [Option.map_some, Option.some.injEq]
    constructor
    · intro hh
      exact ⟨h, rfl, hh.symm⟩
    · intro hh
      rcases hh with ⟨h2, h2eq, h3⟩
      rw [h2eq]
      exact h3.symm

theorem deliverFinish_none_spec (held : Nat → Nat) (g r : List (Nat × Nat))
    (receipt : List String) (rep : Bool) (c : Nat) :
    (deliverFinish held g r none receipt rep c).held = giveAll (giveAll held g) r ∧
      (deliverFinish held g r none receipt rep c).receipt = receipt ∧
      (deliverFinish held g r none receipt rep c).status = questStatusAfterFinish rep ∧
      (deliverFinish held g r none receipt rep c).cond = 0 ∧
      (deliverFinish held g r none receipt rep c).completions = c + 1 ∧
      (deliverFinish held g r none receipt rep c).rewards = g ++ r := by
  simp [deliverFinish]

theorem deliverFinish_some_first_spec (held : Nat → Nat) (g r : List (Nat × Nat))
    (key : String) (item amt : Nat) (receipt : List String) (rep : Bool) (c : Nat)
    (h : key ∉ receipt) :
    (deliverFinish held g r (some (key, item, amt)) receipt rep c).held =
        giveAll (giveAll (giveAll held g) r) [(item, amt)] ∧
      (deliverFinish held g r (some (key, item, amt)) receipt rep c).receipt =
        key :: receipt ∧
      (deliverFinish held g r (some (key, item, amt)) receipt rep c).status =
        questStatusAfterFinish rep ∧
      (deliverFinish held g r (some (key, item, amt)) receipt rep c).cond = 0 ∧
      (deliverFinish held g r (some (key, item, amt)) receipt rep c).completions = c + 1 ∧
      (deliverFinish held g r (some (key, item, amt)) receipt rep c).rewards =
        g ++ r ++ [(item, amt)] := by
  simp [deliverFinish, h]

theorem deliverFinish_some_already_spec (held : Nat → Nat) (g r : List (Nat × Nat))
    (key : String) (item amt : Nat) (receipt : List String) (rep : Bool) (c : Nat)
    (h : key ∈ receipt) :
    (deliverFinish held g r (some (key, item, amt)) receipt rep c).held =
        giveAll (giveAll held g) r ∧
      (deliverFinish held g r (some (key, item, amt)) receipt rep c).receipt = receipt ∧
      (deliverFinish held g r (some (key, item, amt)) receipt rep c).status =
        questStatusAfterFinish rep ∧
      (deliverFinish held g r (some (key, item, amt)) receipt rep c).cond = 0 ∧
      (deliverFinish held g r (some (key, item, amt)) receipt rep c).completions = c + 1 ∧
      (deliverFinish held g r (some (key, item, amt)) receipt rep c).rewards = g ++ r := by
  simp [deliverFinish, h]

theorem deliverFinish_rewards_mono (held : Nat → Nat) (g r : List (Nat × Nat))
    (once : Option (String × Nat × Nat)) (receipt : List String) (rep : Bool) (c : Nat)
    (id : Nat) :
    getItem (giveAll (giveAll held g) r) id ≤
      getItem (deliverFinish held g r once receipt rep c).held id := by
  cases once with
  | none => simp [deliverFinish]
  | some p =>
    rcases p with ⟨key, item, amt⟩
    by_cases h : key ∈ receipt
    · simp [deliverFinish, h]
    · simp only [deliverFinish, h, if_false]
      exact getItem_giveAll_ge _ _ id

theorem deliverFinish_status_repeatable (held : Nat → Nat) (g r : List (Nat × Nat))
    (once : Option (String × Nat × Nat)) (receipt : List String) (c : Nat) :
    (deliverFinish held g r once receipt true c).status = .created := by
  cases once with
  | none => simp [deliverFinish, questStatusAfterFinish]
  | some p =>
    rcases p with ⟨key, item, amt⟩
    by_cases h : key ∈ receipt <;> simp [deliverFinish, h, questStatusAfterFinish]

theorem deliverFinish_status_nonrepeatable (held : Nat → Nat) (g r : List (Nat × Nat))
    (once : Option (String × Nat × Nat)) (receipt : List String) (c : Nat) :
    (deliverFinish held g r once receipt false c).status = .completed := by
  cases once with
  | none => simp [deliverFinish, questStatusAfterFinish]
  | some p =>
    rcases p with ⟨key, item, amt⟩
    by_cases h : key ∈ receipt <;> simp [deliverFinish, h, questStatusAfterFinish]

theorem deliverFinish_completions (held : Nat → Nat) (g r : List (Nat × Nat))
    (once : Option (String × Nat × Nat)) (receipt : List String) (rep : Bool) (c : Nat) :
    (deliverFinish held g r once receipt rep c).completions = c + 1 := by
  cases once with
  | none => simp [deliverFinish]
  | some p =>
    rcases p with ⟨key, item, amt⟩
    by_cases h : key ∈ receipt <;> simp [deliverFinish, h]

theorem gatherStep_alreadyHeld (held : Nat → Nat) (takes gives : List (Nat × Nat))
    (h : givesAlreadyHeld held gives = true) :
    (gatherStep held takes gives).ok = false ∧
      (gatherStep held takes gives).code = some "already_held" ∧
      (gatherStep held takes gives).held = held := by
  unfold gatherStep
  simp [h]

theorem gatherStep_missingTake (held : Nat → Nat) (takes gives : List (Nat × Nat))
    (hg : givesAlreadyHeld held gives = false) (ht : takeAll held takes = none) :
    (gatherStep held takes gives).ok = false ∧
      (gatherStep held takes gives).code = some "missing_take" ∧
      (gatherStep held takes gives).held = held := by
  unfold gatherStep
  simp [hg, ht]

theorem gatherStep_ok (held : Nat → Nat) (takes gives : List (Nat × Nat))
    (h : Nat → Nat) (hg : givesAlreadyHeld held gives = false)
    (ht : takeAll held takes = some h) :
    (gatherStep held takes gives).ok = true ∧
      (gatherStep held takes gives).code = none ∧
      (gatherStep held takes gives).held = giveAll h gives := by
  unfold gatherStep
  simp [hg, ht]

theorem gatherStep_ok_iff (held : Nat → Nat) (takes gives : List (Nat × Nat)) :
    (gatherStep held takes gives).ok = true ↔
      givesAlreadyHeld held gives = false ∧ ∃ h, takeAll held takes = some h := by
  unfold gatherStep
  by_cases hg : givesAlreadyHeld held gives = true
  · simp [hg]
  · have hg' : givesAlreadyHeld held gives = false := by
      cases h : givesAlreadyHeld held gives <;> simp_all
    cases ht : takeAll held takes with
    | none => simp [hg', ht]
    | some h => simp [hg', ht]

theorem reissueStep_notNeeded (held : Nat → Nat) (takes recovery : List (Nat × Nat))
    (h : takesAffordable held takes = true) :
    (reissueStep held takes recovery).ok = false ∧
      (reissueStep held takes recovery).code = some "already_has_takes" ∧
      (reissueStep held takes recovery).held = held := by
  unfold reissueStep
  simp [h]

theorem reissueStep_needed (held : Nat → Nat) (takes recovery : List (Nat × Nat))
    (h : takesAffordable held takes = false) :
    (reissueStep held takes recovery).ok = true ∧
      (reissueStep held takes recovery).code = none ∧
      (reissueStep held takes recovery).held = giveAll held recovery := by
  unfold reissueStep
  simp [h]

theorem reissueStep_recovery_ge (held : Nat → Nat) (takes recovery : List (Nat × Nat))
    (id : Nat) :
    getItem held id ≤ getItem (reissueStep held takes recovery).held id := by
  unfold reissueStep
  by_cases h : takesAffordable held takes = true
  · simp [h]
  · simp only [h, if_false]
    exact getItem_giveAll_ge held recovery id

theorem nextCond_some (cond c : Nat) : nextCond cond (some c) = c := rfl

theorem nextCond_none (cond : Nat) : nextCond cond none = cond := rfl

theorem deliverNextCond_advance (cond advance : Nat) :
    nextCond cond (some advance) = advance := rfl

/-! ## quest.declarative_exchange_convert -/

theorem exchangeStep_ok (held : Nat → Nat) (cond nextCondValue : Nat)
    (takes gives consumeAll : List (Nat × Nat)) (h : takesAffordable held takes = true) :
    (exchangeStep held cond nextCondValue takes gives consumeAll).ok = true ∧
      (exchangeStep held cond nextCondValue takes gives consumeAll).code = none ∧
      (exchangeStep held cond nextCondValue takes gives consumeAll).held =
        giveAll (applyTakesUnchecked (applyTakesUnchecked held consumeAll) takes) gives ∧
      (exchangeStep held cond nextCondValue takes gives consumeAll).cond = nextCondValue := by
  unfold exchangeStep
  simp [h]

theorem exchangeStep_missingTake (held : Nat → Nat) (cond nextCondValue : Nat)
    (takes gives consumeAll : List (Nat × Nat)) (h : takesAffordable held takes = false) :
    (exchangeStep held cond nextCondValue takes gives consumeAll).ok = false ∧
      (exchangeStep held cond nextCondValue takes gives consumeAll).code = some "missing_take" ∧
      (exchangeStep held cond nextCondValue takes gives consumeAll).held = held ∧
      (exchangeStep held cond nextCondValue takes gives consumeAll).cond = cond := by
  unfold exchangeStep
  simp [h]

theorem exchangeStep_ok_iff (held : Nat → Nat) (cond nextCondValue : Nat)
    (takes gives consumeAll : List (Nat × Nat)) :
    (exchangeStep held cond nextCondValue takes gives consumeAll).ok = true ↔
      takesAffordable held takes = true := by
  unfold exchangeStep
  by_cases h : takesAffordable held takes = true
  · simp [h]
  · simp [h]

theorem exchangeStep_failure_unchanged (held : Nat → Nat) (cond nextCondValue : Nat)
    (takes gives consumeAll : List (Nat × Nat))
    (h : (exchangeStep held cond nextCondValue takes gives consumeAll).ok = false) :
    (exchangeStep held cond nextCondValue takes gives consumeAll).held = held := by
  cases ha : takesAffordable held takes with
  | false => simp [exchangeStep, ha]
  | true =>
    simp [exchangeStep, ha] at h

theorem convertFactor_at_least_min (roll : Rat) (min max : Nat) :
    min ≤ convertFactor roll min max := by
  unfold convertFactor
  exact Nat.le_add_right min _

theorem convertFactor_roll_zero (min max : Nat) :
    convertFactor 0 min max = min := by
  unfold convertFactor
  have hzero : (0 : Rat) * ((max - min + 1 : Nat) : Rat) = 0 := by grind
  rw [hzero]
  have hfl : C4Spec.Quest.floorClamped 0 = 0 := C4Spec.Proofs.Quest.floorClamped_zero
  rw [hfl]
  omega

theorem convertFactor_known_min : convertFactor 0 1 3 = 1 := by
  have h := convertFactor_roll_zero 1 3
  simpa using h

theorem floorClamped_eq_of_bounds {x : Rat} {n : Nat}
    (h1 : (n : Rat) ≤ x) (h2 : x < (n : Rat) + 1) :
    C4Spec.Quest.floorClamped x = n := by
  have hle : (n : Int) ≤ Rat.floor x := by
    rw [Rat.le_floor_iff, Rat.intCast_natCast]
    exact h1
  have hlt : Rat.floor x < (n : Int) + 1 := by
    rw [Rat.floor_lt_iff]
    have hcast : (((n : Int) + 1 : Int) : Rat) = (n : Rat) + 1 := by
      rw [show ((n : Int) + 1 : Int) = ((n + 1 : Nat) : Int) by omega]
      rw [Rat.intCast_natCast]
      rw [Rat.natCast_add]
      simp
    rw [hcast]
    exact h2
  have hfloor : Rat.floor x = (n : Int) := by omega
  unfold C4Spec.Quest.floorClamped
  rw [show Rat.floor x = (n : Int) from hfloor]
  rw [Int.max_eq_right (Int.natCast_nonneg n)]
  exact Int.toNat_natCast n

theorem convertFactor_known_max : convertFactor (999 / 1000) 1 3 = 3 := by
  unfold convertFactor
  have hfl : C4Spec.Quest.floorClamped ((999 / 1000 : Rat) * ((3 - 1 + 1 : Nat) : Rat)) = 2 := by
    apply floorClamped_eq_of_bounds (n := 2) <;> grind
  rw [hfl]

theorem convertAllStep_missingFrom (held : Nat → Nat) (cond src dst amount min max : Nat)
    (roll : Rat) (hz : held src = 0) :
    (convertAllStep held cond src dst amount min max roll).ok = false ∧
      (convertAllStep held cond src dst amount min max roll).code = some "missing_from" ∧
      (convertAllStep held cond src dst amount min max roll).held = held ∧
      (convertAllStep held cond src dst amount min max roll).consumed = 0 ∧
      (convertAllStep held cond src dst amount min max roll).cond = cond := by
  unfold convertAllStep
  simp [hz]

theorem convertAllStep_ok (held : Nat → Nat) (cond src dst amount min max : Nat)
    (roll : Rat) (hz : held src ≠ 0) :
    (convertAllStep held cond src dst amount min max roll).ok = true ∧
      (convertAllStep held cond src dst amount min max roll).code = none ∧
      (convertAllStep held cond src dst amount min max roll).held =
        addItem (setItem held src 0) dst (amount * convertFactor roll min max) ∧
      (convertAllStep held cond src dst amount min max roll).factor =
        convertFactor roll min max ∧
      (convertAllStep held cond src dst amount min max roll).consumed = held src ∧
      (convertAllStep held cond src dst amount min max roll).cond = cond := by
  unfold convertAllStep
  have hz' : ¬ held src = 0 := hz
  simp [hz']

theorem convertAllStep_ok_iff (held : Nat → Nat) (cond src dst amount min max : Nat)
    (roll : Rat) :
    (convertAllStep held cond src dst amount min max roll).ok = true ↔ held src ≠ 0 := by
  unfold convertAllStep
  by_cases h : held src = 0
  · simp [h]
  · simp [h]

theorem convertAllStep_consumes_all (held : Nat → Nat) (cond src dst amount min max : Nat)
    (roll : Rat) (hz : held src ≠ 0) (hne : dst ≠ src) :
    getItem (convertAllStep held cond src dst amount min max roll).held src = 0 := by
  rcases (convertAllStep_ok held cond src dst amount min max roll hz) with ⟨_, _, hheld, _⟩
  rw [hheld]
  have hne' : src ≠ dst := fun h => hne h.symm
  simp [getItem, addItem, setItem, hne']

theorem convertAllStep_credit (held : Nat → Nat) (cond src dst amount min max : Nat)
    (roll : Rat) (hz : held src ≠ 0) (hne : dst ≠ src) :
    getItem (convertAllStep held cond src dst amount min max roll).held dst =
      held dst + amount * convertFactor roll min max := by
  rcases (convertAllStep_ok held cond src dst amount min max roll hz) with ⟨_, _, hheld, _⟩
  rw [hheld]
  have hne' : dst ≠ src := hne
  simp [getItem, addItem, setItem, hne']

/-! ## quest.definition_integrity -/

def dropHalf : DropSpec := { chance := some (1 / 2), extraChances := [] }
def dropZero : DropSpec := { chance := some 0, extraChances := [] }
def dropOver : DropSpec := { chance := some (11 / 10), extraChances := [] }

theorem dropValid_half : dropValid dropHalf = true := by
  unfold dropValid dropHalf
  simp [decide_eq_true_eq]
  grind

theorem dropValid_zero : dropValid dropZero = false := by
  unfold dropValid dropZero
  simp [decide_eq_true_eq]

theorem dropValid_overOne : dropValid dropOver = false := by
  unfold dropValid dropOver
  simp [decide_eq_true_eq]
  grind

def stageKillValid : StageSpec :=
  { kind := .killCollect, drops := [dropHalf], objectiveCounts := [5], choiceCount := 0,
    events := [], nextIndices := [], prices := [], npc := 0, sources := [], takes := [] }

def stageChoiceNoChoices : StageSpec :=
  { kind := .choice, drops := [], objectiveCounts := [], choiceCount := 0, events := ["a"],
    nextIndices := [1], prices := [], npc := 0, sources := [], takes := [] }

def stageChoiceNextOut : StageSpec :=
  { kind := .choice, drops := [], objectiveCounts := [], choiceCount := 1, events := ["a"],
    nextIndices := [2], prices := [], npc := 0, sources := [], takes := [] }

def stageChoiceNextOk : StageSpec :=
  { kind := .choice, drops := [], objectiveCounts := [], choiceCount := 1, events := ["a"],
    nextIndices := [1], prices := [], npc := 0, sources := [], takes := [] }

def stageKillNoDrops : StageSpec :=
  { kind := .killCollect, drops := [], objectiveCounts := [1], choiceCount := 0,
    events := [], nextIndices := [], prices := [], npc := 0, sources := [], takes := [] }

def stageKillZeroObjective : StageSpec :=
  { kind := .killCollect, drops := [dropHalf], objectiveCounts := [0], choiceCount := 0,
    events := [], nextIndices := [], prices := [], npc := 0, sources := [], takes := [] }

def stageCollectNoNpc : StageSpec :=
  { kind := .collect, drops := [dropHalf], objectiveCounts := [], choiceCount := 0,
    events := [], nextIndices := [], prices := [1], npc := 0, sources := [], takes := [] }

def stageGatherNoSources : StageSpec :=
  { kind := .gather, drops := [], objectiveCounts := [1], choiceCount := 0,
    events := [], nextIndices := [], prices := [], npc := 0, sources := [], takes := [] }

def stageDeliverNoTakes : StageSpec :=
  { kind := .deliver, drops := [], objectiveCounts := [1], choiceCount := 0,
    events := [], nextIndices := [], prices := [], npc := 0, sources := [], takes := [] }

def stageKillChanceZero : StageSpec := { stageKillValid with drops := [dropZero] }

def stageKillChanceOver : StageSpec := { stageKillValid with drops := [dropOver] }

def defValid : DefSpec := { name := "Q", stages := [stageKillValid] }
def defEmptyName : DefSpec := { defValid with name := "" }
def defEmptyStages : DefSpec := { defValid with stages := [] }
def defChoiceNoChoices : DefSpec := { defValid with stages := [stageChoiceNoChoices] }
def defChoiceNextOut : DefSpec := { defValid with stages := [stageChoiceNextOut] }
def defKillNoDrops : DefSpec := { defValid with stages := [stageKillNoDrops] }
def defKillZeroObjective : DefSpec := { defValid with stages := [stageKillZeroObjective] }
def defCollectNoNpc : DefSpec := { defValid with stages := [stageCollectNoNpc] }
def defGatherNoSources : DefSpec := { defValid with stages := [stageGatherNoSources] }
def defDeliverNoTakes : DefSpec := { defValid with stages := [stageDeliverNoTakes] }
def defChanceZero : DefSpec := { defValid with stages := [stageKillChanceZero] }
def defChanceOver : DefSpec := { defValid with stages := [stageKillChanceOver] }

theorem stageValid_iff (totalStages : Nat) (st : StageSpec) :
    stageValid totalStages st = true ↔
      (match st.kind with
       | .choice => (0 < st.choiceCount ∧ st.events ≠ []) ∧
           ∀ n, n ∈ st.nextIndices → 1 ≤ n ∧ n ≤ totalStages
       | .killCollect => (st.drops ≠ [] ∧ st.objectiveCounts ≠ []) ∧
           ∀ n, n ∈ st.objectiveCounts → 0 < n
       | .collect => (st.drops ≠ [] ∧ st.prices ≠ []) ∧ 0 < st.npc
       | .gather => (st.sources ≠ [] ∧ st.objectiveCounts ≠ []) ∧
           ∀ s, s ∈ st.sources → s ≠ []
       | .deliver => st.takes ≠ [] ∧ st.objectiveCounts ≠ []
       | .other => True) ∧
        (∀ d, d ∈ st.drops → dropValid d = true) := by
  unfold stageValid
  cases st.kind <;> simp [Bool.and_eq_true, decide_eq_true_eq, List.all_eq_true, and_assoc]

theorem definitionValid_iff (d : DefSpec) :
    definitionValid d = true ↔
      0 < d.name.length ∧ 0 < d.stages.length ∧
        ∀ st, st ∈ d.stages → stageValid d.stages.length st = true := by
  unfold definitionValid
  simp only [Bool.and_eq_true, decide_eq_true_eq, List.all_eq_true]
  constructor
  · intro h
    exact ⟨h.1.1, h.1.2, h.2⟩
  · intro h
    exact ⟨⟨h.1, h.2.1⟩, h.2.2⟩

theorem definitionValid_valid : definitionValid defValid = true := by
  have hQ : 0 < "Q".length := by decide
  unfold definitionValid defValid
  simp only [Bool.and_eq_true, decide_eq_true_eq, List.all_eq_true,
    List.length_cons, List.length_nil, List.mem_singleton]
  refine ⟨⟨hQ, by decide⟩, ?_⟩
  intro st hst
  subst hst
  unfold stageValid stageKillValid
  simp [dropValid_half, decide_eq_true_eq]

theorem definitionValid_empty_name : definitionValid defEmptyName = false := by
  unfold definitionValid defEmptyName defValid
  simp

theorem definitionValid_empty_stages : definitionValid defEmptyStages = false := by
  unfold definitionValid defEmptyStages defValid
  simp

theorem definitionValid_choice_no_choices : definitionValid defChoiceNoChoices = false := by
  unfold definitionValid defChoiceNoChoices defValid
  simp [stageValid, stageChoiceNoChoices]

theorem definitionValid_choice_next_out_of_range : definitionValid defChoiceNextOut = false := by
  unfold definitionValid defChoiceNextOut defValid
  simp [stageValid, stageChoiceNextOut]

theorem definitionValid_kill_no_drops : definitionValid defKillNoDrops = false := by
  unfold definitionValid defKillNoDrops defValid
  simp [stageValid, stageKillNoDrops]

theorem definitionValid_kill_zero_objective : definitionValid defKillZeroObjective = false := by
  unfold definitionValid defKillZeroObjective defValid
  simp [stageValid, stageKillZeroObjective, dropValid_half]

theorem definitionValid_collect_no_npc : definitionValid defCollectNoNpc = false := by
  unfold definitionValid defCollectNoNpc defValid
  simp [stageValid, stageCollectNoNpc]

theorem definitionValid_gather_no_sources : definitionValid defGatherNoSources = false := by
  unfold definitionValid defGatherNoSources defValid
  simp [stageValid, stageGatherNoSources]

theorem definitionValid_deliver_no_takes : definitionValid defDeliverNoTakes = false := by
  unfold definitionValid defDeliverNoTakes defValid
  simp [stageValid, stageDeliverNoTakes]

theorem definitionValid_chance_zero : definitionValid defChanceZero = false := by
  unfold definitionValid defChanceZero defValid stageKillChanceZero
  simp [stageValid, stageKillValid, dropValid_zero]

theorem definitionValid_chance_over_one : definitionValid defChanceOver = false := by
  unfold definitionValid defChanceOver defValid stageKillChanceOver
  simp [stageValid, stageKillValid, dropValid_overOne]

theorem definitionValid_invalid_cases :
    definitionValid defEmptyName = false ∧
      definitionValid defEmptyStages = false ∧
      definitionValid defChoiceNoChoices = false ∧
      definitionValid defChoiceNextOut = false ∧
      definitionValid defKillNoDrops = false ∧
      definitionValid defKillZeroObjective = false ∧
      definitionValid defCollectNoNpc = false ∧
      definitionValid defGatherNoSources = false ∧
      definitionValid defDeliverNoTakes = false ∧
      definitionValid defChanceZero = false ∧
      definitionValid defChanceOver = false := by
  exact ⟨definitionValid_empty_name, definitionValid_empty_stages,
    definitionValid_choice_no_choices, definitionValid_choice_next_out_of_range,
    definitionValid_kill_no_drops, definitionValid_kill_zero_objective,
    definitionValid_collect_no_npc, definitionValid_gather_no_sources,
    definitionValid_deliver_no_takes, definitionValid_chance_zero,
    definitionValid_chance_over_one⟩

theorem stageValid_choice_next_bounds :
    stageValid 1 stageChoiceNextOut = false ∧ stageValid 1 stageChoiceNextOk = true := by
  constructor <;> simp [stageValid, stageChoiceNextOut, stageChoiceNextOk]
/-! ## quest.forest_watch_chain -/

theorem forestWatchQuests_audit :
    forestWatchQuests = [1002, 1003, 1004, 1005, 1006] ∧ forestWatchQuests.length = 5 ∧
      forestWatchQuests.Nodup := by decide

theorem forestAllowed_ch0_iff (level : Nat) :
    forestAllowed 0 level false = true ↔ 65 ≤ level := by
  unfold forestAllowed forestWatchMinLevel
  simp [decide_eq_true_eq]

theorem forestAllowed_ch_iff (chapter level : Nat) (prev : Bool) (hch : chapter ≠ 0) :
    forestAllowed chapter level prev = true ↔ 65 ≤ level ∧ prev = true := by
  unfold forestAllowed forestWatchMinLevel
  have hne : (chapter == 0) = false := by
    simp [hch]
  simp [decide_eq_true_eq, hne]

theorem forestAllowed_ch0_l65 : forestAllowed 0 65 false = true := by decide

theorem forestAllowed_ch0_l64 : forestAllowed 0 64 false = false := by decide

theorem forestAllowed_ch1_prev : forestAllowed 1 65 true = true := by decide

theorem forestAllowed_ch1_missing : forestAllowed 1 65 false = false := by decide

theorem forestAllowed_ch4_prev : forestAllowed 4 75 true = true := by decide

theorem forestClientJournal_false : forestClientJournal = false := rfl

theorem decodeKills_none : decodeKills none = [] := rfl

theorem decodeKills_normal : decodeKills (some [2, 0, 1, 5, 0]) = [2, 0, 1, 5, 0] := by decide

theorem decodeKills_negative : decodeKills (some [-1, 2]) = [0, 2] := by decide

theorem decodeKills_length (xs : List Int) : (decodeKills (some xs)).length = xs.length := by
  induction xs with
  | nil => rfl
  | cons x rest ih => simp [decodeKills, ih]

theorem decodeKills_sound (xs : List Int) (n : Nat) (hn : n ∈ decodeKills (some xs)) :
    (∃ x, x ∈ xs ∧ 0 ≤ x ∧ x.toNat = n) ∨ n = 0 := by
  induction xs with
  | nil => simp [decodeKills] at hn
  | cons x rest ih =>
    simp only [decodeKills, List.mem_map] at hn
    rcases hn with ⟨y, hy, heq⟩
    by_cases h0 : 0 ≤ y
    · left
      refine ⟨y, by simp [hy], h0, ?_⟩
      rw [← heq]
      simp [h0]
    · right
      rw [← heq]
      simp [h0]

theorem forestAbandon_resets :
    forestAbandon.status = .created ∧ forestAbandon.cond = 0 ∧ forestAbandon.kills = [] := by
  decide

end C4Spec.Proofs.QuestFlow
