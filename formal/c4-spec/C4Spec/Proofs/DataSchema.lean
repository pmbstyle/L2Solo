import C4Spec.DataSchema
import C4Spec.Proofs.Rewards
import C4Spec.Proofs.Npc

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.DataSchema

open C4Spec.DataSchema C4Spec.Rewards C4Spec.Npc C4Spec.Proofs.Rewards C4Spec.Proofs.Npc

/-! Clean-room proofs for the D7 data invariants. Every theorem is audited in
`C4Spec/CheckAxioms.lean`. -/

/-! ## Shared reference-closure and duplicate helpers -/

theorem missingRefs_eq_nil_iff (refs cat : List Nat) :
    missingRefs refs cat = [] ↔ ∀ r, r ∈ refs → r ∈ cat := by
  unfold missingRefs
  rw [List.filter_eq_nil_iff]
  constructor
  · intro h r hr
    by_cases hc : r ∈ cat
    · exact hc
    · have h2 := h r hr
      have h3 : (!decide (r ∈ cat)) = true := by simp [hc]
      rw [h3] at h2
      exact absurd rfl h2
  · intro h r hr
    simp [h r hr]

theorem countP_partition {α : Type} (p : α → Bool) (l : List α) :
    l.countP p + l.countP (fun x => !p x) = l.length := by
  induction l with
  | nil => simp
  | cons a t ih =>
    rw [List.countP_cons, List.countP_cons, List.length_cons]
    by_cases h : p a = true
    · have h' : (!p a) = false := by simp [h]
      simp [h]; omega
    · have hp : p a = false := by cases hp : p a <;> simp_all
      have h' : (!p a) = true := by simp [hp]
      simp [hp]; omega

theorem filter_partition {α : Type} (p : α → Bool) (l : List α) :
    (l.filter p).length + (l.filter (fun x => !p x)).length = l.length := by
  rw [← List.countP_eq_length_filter, ← List.countP_eq_length_filter]
  exact countP_partition p l

theorem refs_partition (refs cat : List Nat) :
    (resolvedRefs refs cat).length + (missingRefs refs cat).length = refs.length := by
  unfold resolvedRefs missingRefs
  exact filter_partition (fun r => decide (r ∈ cat)) refs

theorem resolved_eq_total_of_missing_zero (refs cat : List Nat)
    (h : (missingRefs refs cat).length = 0) :
    (resolvedRefs refs cat).length = refs.length := by
  have hp := refs_partition refs cat
  omega

theorem refCensus_closed_resolved_eq_total (c : RefCensus)
    (hc : c.Consistent = true) (hm : c.missing = 0) : c.resolved = c.total := by
  unfold RefCensus.Consistent at hc
  have h := beq_iff_eq.mp hc
  omega

theorem mem_addUnique (x y : Nat) (l : List Nat) :
    y ∈ addUnique x l ↔ y = x ∨ y ∈ l := by
  unfold addUnique
  by_cases h : x ∈ l
  · simp only [h, if_true]
    constructor
    · intro hy; exact Or.inr hy
    · intro hy
      rcases hy with rfl | hy
      · exact h
      · exact hy
  · simp only [h, if_false, List.mem_cons]

theorem mem_dedupList (y : Nat) (l : List Nat) : y ∈ dedupList l ↔ y ∈ l := by
  induction l with
  | nil => simp [dedupList]
  | cons x xs ih =>
    simp [dedupList, mem_addUnique, ih, List.mem_cons]

theorem nodup_addUnique (x : Nat) (l : List Nat) (h : l.Nodup) : (addUnique x l).Nodup := by
  unfold addUnique
  by_cases hx : x ∈ l
  · simp [hx, h]
  · simp [hx, List.nodup_cons, hx, h]

theorem nodup_dedupList (l : List Nat) : (dedupList l).Nodup := by
  induction l with
  | nil => simp [dedupList]
  | cons x xs ih => exact nodup_addUnique x (dedupList xs) ih

theorem addUnique_idem (x : Nat) (l : List Nat) :
    addUnique x (addUnique x l) = addUnique x l := by
  unfold addUnique
  by_cases h : x ∈ l
  · simp [h]
  · simp [h]

theorem dedupList_dup (x : Nat) (xs : List Nat) :
    dedupList (x :: x :: xs) = dedupList (x :: xs) := by
  simp only [dedupList]
  rw [addUnique_idem]

theorem length_dedupList_le (l : List Nat) : (dedupList l).length ≤ l.length := by
  induction l with
  | nil => simp [dedupList]
  | cons x xs ih =>
    simp only [dedupList]
    unfold addUnique
    by_cases hx : x ∈ dedupList xs
    · simp [hx]; omega
    · simp [hx]; omega

theorem duplicate_partition (l : List Nat) :
    (dedupList l).length + duplicateCount l = l.length := by
  unfold duplicateCount
  have := length_dedupList_le l
  omega

theorem dedup_effect (f : Nat → Nat) (x : Nat) (xs : List Nat) :
    ((dedupList (x :: x :: xs)).map f).sum = ((dedupList (x :: xs)).map f).sum := by
  rw [dedupList_dup]

/-! ## npc.template_precedence -/

theorem firstSource_nil (id : Nat) : firstSource [] id = none := rfl

theorem firstSource_head {s : List Nat} {ss : List (List Nat)} {id : Nat} (h : id ∈ s) :
    firstSource (s :: ss) id = some 0 := by
  simp [firstSource, h]

theorem firstSource_tail {s : List Nat} {ss : List (List Nat)} {id : Nat} (h : id ∉ s) :
    firstSource (s :: ss) id = (firstSource ss id).map (fun i => i + 1) := by
  simp [firstSource, h]

theorem firstSource_lt {sources : List (List Nat)} {id : Nat} {i : Nat}
    (h : firstSource sources id = some i) : i < sources.length := by
  induction sources generalizing i with
  | nil => simp [firstSource] at h
  | cons s ss ih =>
    by_cases hs : id ∈ s
    · rw [firstSource_head hs] at h
      cases h
      simp
    · rw [firstSource_tail hs] at h
      cases hss : firstSource ss id with
      | none => simp [hss] at h
      | some j =>
        simp [hss] at h
        have hij : i = j + 1 := by omega
        subst hij
        have := ih hss
        simp [List.length_cons]; omega

theorem firstSource_sound {sources : List (List Nat)} {id : Nat} {i : Nat}
    (h : firstSource sources id = some i) :
    ∃ s, sources[i]? = some s ∧ id ∈ s := by
  induction sources generalizing i with
  | nil => simp [firstSource] at h
  | cons s ss ih =>
    by_cases hs : id ∈ s
    · rw [firstSource_head hs] at h
      cases h
      exact ⟨s, by simp, hs⟩
    · rw [firstSource_tail hs] at h
      cases hss : firstSource ss id with
      | none => simp [hss] at h
      | some j =>
        simp [hss] at h
        have hij : i = j + 1 := by omega
        subst hij
        rcases ih hss with ⟨t, ht, hit⟩
        exact ⟨t, by rw [List.getElem?_cons_succ]; exact ht, hit⟩

theorem firstSource_no_earlier {sources : List (List Nat)} {id : Nat} {i : Nat}
    (h : firstSource sources id = some i) :
    ∀ j, j < i → ∀ t, sources[j]? = some t → id ∉ t := by
  induction sources generalizing i with
  | nil => simp [firstSource] at h
  | cons s ss ih =>
    by_cases hs : id ∈ s
    · rw [firstSource_head hs] at h
      cases h
      intro j hj
      omega
    · rw [firstSource_tail hs] at h
      cases hss : firstSource ss id with
      | none => simp [hss] at h
      | some k =>
        simp [hss] at h
        have hik : i = k + 1 := by omega
        subst hik
        intro j hj t ht
        cases j with
        | zero =>
          simp at ht
          subst ht
          exact hs
        | succ j' =>
          simp only [List.getElem?_cons_succ] at ht
          exact ih hss j' (by omega) t ht

theorem firstSource_unique {sources : List (List Nat)} {id : Nat} {i j : Nat}
    (hi : firstSource sources id = some i) (hj : firstSource sources id = some j) :
    i = j := by
  by_cases hlt : i < j
  · rcases firstSource_sound hi with ⟨s, hsget, hmem⟩
    exact absurd hmem (firstSource_no_earlier hj i hlt s hsget)
  · by_cases hgt : j < i
    · rcases firstSource_sound hj with ⟨s, hsget, hmem⟩
      exact absurd hmem (firstSource_no_earlier hi j hgt s hsget)
    · omega

theorem missingFromPresence_eq_nil_iff (ids : List Nat) (present : Nat → Bool) :
    missingFromPresence ids present = [] ↔ ∀ id ∈ ids, present id = true := by
  unfold missingFromPresence
  rw [List.filter_eq_nil_iff]
  constructor
  · intro h id hid
    by_cases hp : present id = true
    · exact hp
    · have h2 := h id hid
      have h3 : (!present id) = true := by cases hh : present id <;> simp_all
      rw [h3] at h2
      exact absurd rfl h2
  · intro h id hid
    have hp := h id hid
    simp [hp]

theorem missingFromPresence_length_all_absent (ids : List Nat) (present : Nat → Bool)
    (h : ∀ id ∈ ids, present id = false) :
    (missingFromPresence ids present).length = ids.length := by
  unfold missingFromPresence
  have hfilter : ids.filter (fun id => !present id) = ids := by
    apply List.filter_eq_self.mpr
    intro id hid
    have hp := h id hid
    simp [hp]
  rw [hfilter]

theorem serviceOverlay_missing_census (present : Nat → Bool)
    (h : ∀ id ∈ serviceOverlayIds, present id = false) :
    (missingFromPresence serviceOverlayIds present).length = 3 := by
  rw [missingFromPresence_length_all_absent serviceOverlayIds present h]
  decide

theorem precedenceCensusConsistent_iff (dataIds synthetic preCutover missing : Nat) :
    precedenceCensusConsistent dataIds synthetic preCutover missing ↔
      dataIds + synthetic + missing = preCutover := Iff.rfl

theorem precedence_census_audit :
    precedenceCensusConsistent 3750 32 3785 3 := by
  unfold precedenceCensusConsistent; decide

/-! ## npc.grand_boss_overlay -/

theorem grandBossOverlay_boss_minion_partition :
    grandBossOverlayIds = grandBossBossIds ++ grandBossMinionIds := rfl

theorem grandBossOverlay_length : grandBossOverlayIds.length = 12 := by decide

theorem grandBossOverlay_nodup : grandBossOverlayIds.Nodup := by decide

theorem grandBossOverlay_boss_count : grandBossBossIds.length = 3 := by decide

theorem grandBossOverlay_minion_count : grandBossMinionIds.length = 9 := by decide

theorem grandBossOverlay_undead_filter :
    grandBossOverlayIds.filter isOverlayUndead = [12054, 12055] := by decide

theorem replaceRows_contains_overlay (base overlay : List (Nat × Nat)) :
    ∀ r, r ∈ overlay → r ∈ replaceRows base overlay := by
  intro r hr
  unfold replaceRows
  exact List.mem_append_right _ hr

theorem replaceRows_kept_base (base overlay : List (Nat × Nat)) (r : Nat × Nat)
    (hr : r ∈ base) :
    r ∈ replaceRows base overlay ↔ overlayIdIn overlay r.1 = false ∨ r ∈ overlay := by
  constructor
  · intro h
    unfold replaceRows at h
    rw [List.mem_append] at h
    rcases h with hf | ho
    · have hf' := List.mem_filter.mp hf
      have hf2 : overlayIdIn overlay r.1 = false := by simpa using hf'.2
      exact Or.inl hf2
    · exact Or.inr ho
  · intro h
    rcases h with hf | ho
    · unfold replaceRows
      apply List.mem_append_left
      rw [List.mem_filter]
      exact ⟨hr, by simp [hf]⟩
    · exact replaceRows_contains_overlay base overlay r ho

theorem replaceRows_removes_shadowed_base (base overlay : List (Nat × Nat)) (r : Nat × Nat)
    (hr : r ∈ base) (hsh : overlayIdIn overlay r.1 = true) (hno : r ∉ overlay) :
    r ∉ replaceRows base overlay := by
  intro hmem
  have h := (replaceRows_kept_base base overlay r hr).mp hmem
  rcases h with hf | ho
  · simp [hsh] at hf
  · exact hno ho

theorem replaceRows_length (base overlay : List (Nat × Nat)) :
    (replaceRows base overlay).length =
      (base.filter (fun r => !overlayIdIn overlay r.1)).length + overlay.length := by
  unfold replaceRows
  exact List.length_append

theorem replaceRows_length_preserved (base overlay : List (Nat × Nat))
    (hshadow : (base.filter (fun r => overlayIdIn overlay r.1)).length = overlay.length) :
    (replaceRows base overlay).length = base.length := by
  have hp := filter_partition (fun r : Nat × Nat => overlayIdIn overlay r.1) base
  have hl := replaceRows_length base overlay
  omega

theorem fullExp_12001 : fullExp 40 (435907 / 320) = 2179535 := by unfold fullExp; grind

theorem fullExp_12052 : fullExp 50 (2041407 / 2500) = 2041407 := by unfold fullExp; grind

theorem fullExp_minion_zero : fullExp 50 0 = 0 := by unfold fullExp; grind

/-! ## npc.raid_entity_balance -/

theorem roundHalfUpClamped_eq_of_bounds {x : Rat} {n : Nat}
    (h1 : ((n : Int) : Rat) - 1 / 2 ≤ x) (h2 : x < ((n : Int) : Rat) + 1 / 2) :
    roundHalfUpClamped x = n := by
  unfold roundHalfUpClamped
  have hr : roundHalfUp x = (n : Int) := roundHalfUp_eq_of_bounds h1 h2
  rw [hr]
  have hnn : (0 : Int) ≤ (n : Int) := Int.natCast_nonneg n
  rw [Int.max_eq_right hnn]
  exact Int.toNat_natCast n

theorem weakenedValue_eq (v : Rat) (n : Nat) (hn : 1 ≤ n)
    (h1 : ((n : Int) : Rat) - 1 / 2 ≤ v * (3 / 4))
    (h2 : v * (3 / 4) < ((n : Int) : Rat) + 1 / 2) :
    weakenedValue v = n := by
  unfold weakenedValue raidEntityScale
  rw [roundHalfUpClamped_eq_of_bounds (n := n) h1 h2]
  exact Nat.max_eq_right hn

theorem weakenedValue_ge_one (v : Rat) : 1 ≤ weakenedValue v := by
  unfold weakenedValue
  exact Nat.le_max_left 1 _

theorem weakenedValue_mono {v₁ v₂ : Rat} (h : v₁ ≤ v₂) :
    weakenedValue v₁ ≤ weakenedValue v₂ := by
  unfold weakenedValue
  apply Nat.max_le.mpr
  constructor
  · exact Nat.le_max_left 1 _
  · have h34 : (0 : Rat) ≤ 3 / 4 := by grind
    have hm := roundHalfUpClamped_monotone (Rat.mul_le_mul_of_nonneg_right h h34)
    exact Nat.le_trans hm (Nat.le_max_right 1 _)

theorem weakenedValue_known :
    weakenedValue 61 = 46 ∧ weakenedValue 857 = 643 ∧ weakenedValue 6 = 5 ∧
      weakenedValue 348 = 261 ∧ weakenedValue 23712 = 17784 ∧
      weakenedValue (5881 / 50) = 88 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_⟩
  · apply weakenedValue_eq (n := 46) <;> grind
  · apply weakenedValue_eq (n := 643) <;> grind
  · apply weakenedValue_eq (n := 5) <;> grind
  · apply weakenedValue_eq (n := 261) <;> grind
  · apply weakenedValue_eq (n := 17784) <;> grind
  · apply weakenedValue_eq (n := 88) <;> grind

theorem raidBalanceField_raid (v : Rat) : raidBalanceField true v = weakenedValue v := rfl

theorem raidBalanceField_nonRaid (n : Nat) :
    raidBalanceField false (n : Rat) = n := by
  unfold raidBalanceField
  simp [roundHalfUpClamped_natCast]

theorem raidBalance_affected_audit :
    (179 + 407 = 586) ∧ (408 = 407 + 1) := by decide

theorem raidBalance_negative_control_maxHp : weakenedValue 100 = 75 := by
  apply weakenedValue_eq (n := 75) <;> grind

theorem raidBalance_negative_control_nonRaid : raidBalanceField false (1000 : Rat) = 1000 := by
  exact raidBalanceField_nonRaid 1000

/-! ## npc.strong_type_max_hp_mul -/

theorem strongTypeSkillIds_length : strongTypeSkillIds.length = 7 := by decide

theorem strongTypeSkillIds_nodup : strongTypeSkillIds.Nodup := by decide

theorem strongTypeMultiplier_4302_none : strongTypeMultiplier 4302 = none := rfl

theorem strongTypeMultiplier_known :
    strongTypeMultiplier 4303 = some 2 ∧ strongTypeMultiplier 4304 = some 3 ∧
      strongTypeMultiplier 4305 = some 4 ∧ strongTypeMultiplier 4306 = some 5 ∧
      strongTypeMultiplier 4307 = some 6 ∧ strongTypeMultiplier 4310 = some 9 ∧
      strongTypeMultiplier 4311 = some (1 / 2) := by
  refine ⟨rfl, rfl, rfl, rfl, rfl, rfl, rfl⟩

theorem strongTypeMaxHpFor_of_mul (base skillId : Nat) (mul : Rat)
    (h : strongTypeMultiplier skillId = some mul) :
    strongTypeMaxHpFor base skillId = some (C4Spec.Npc.strongTypeMaxHp (base : Rat) mul) := by
  unfold strongTypeMaxHpFor
  rw [h]
  rfl

theorem strongTypeMaxHpFor_794 : strongTypeMaxHpFor 1593 4303 = some 3186 := by
  rw [strongTypeMaxHpFor_of_mul 1593 4303 2 rfl]
  have h : C4Spec.Npc.strongTypeMaxHp ((1593 : Nat) : Rat) 2 = 3186 := by
    simpa using (strongTypeMaxHp_natCast 1593 2)
  rw [h]

theorem strongTypeMaxHpFor_798 : strongTypeMaxHpFor 1870 4303 = some 3740 := by
  rw [strongTypeMaxHpFor_of_mul 1870 4303 2 rfl]
  have h : C4Spec.Npc.strongTypeMaxHp ((1870 : Nat) : Rat) 2 = 3740 := by
    simpa using (strongTypeMaxHp_natCast 1870 2)
  rw [h]

theorem strongTypeMaxHpFor_919 : strongTypeMaxHpFor 541 4311 = some 271 := by
  rw [strongTypeMaxHpFor_of_mul 541 4311 (1 / 2) rfl]
  have h : C4Spec.Npc.strongTypeMaxHp ((541 : Nat) : Rat) (1 / 2) = 271 := by
    rw [strongTypeMaxHp_half]; decide
  rw [h]

theorem strongTypeMaxHpFor_920 : strongTypeMaxHpFor 611 4311 = some 306 := by
  rw [strongTypeMaxHpFor_of_mul 611 4311 (1 / 2) rfl]
  have h : C4Spec.Npc.strongTypeMaxHp ((611 : Nat) : Rat) (1 / 2) = 306 := by
    rw [strongTypeMaxHp_half]; decide
  rw [h]

theorem strongTypeMaxHpFor_921 : strongTypeMaxHpFor 687 4311 = some 344 := by
  rw [strongTypeMaxHpFor_of_mul 687 4311 (1 / 2) rfl]
  have h : C4Spec.Npc.strongTypeMaxHp ((687 : Nat) : Rat) (1 / 2) = 344 := by
    rw [strongTypeMaxHp_half]; decide
  rw [h]

theorem strongTypeMaxHpFor_5189 : strongTypeMaxHpFor 2245 4311 = some 1123 := by
  rw [strongTypeMaxHpFor_of_mul 2245 4311 (1 / 2) rfl]
  have h : C4Spec.Npc.strongTypeMaxHp ((2245 : Nat) : Rat) (1 / 2) = 1123 := by
    rw [strongTypeMaxHp_half]; decide
  rw [h]

theorem strongType_control_5198 : strongTypeMaxHp ((62 : Nat) : Rat) 1 = 62 := by
  rw [strongTypeMaxHp_one_mul]; decide

theorem strongTypeMaxHpFor_unknown_none (base : Nat) :
    strongTypeMaxHpFor base 4302 = none := by
  unfold strongTypeMaxHpFor
  rw [strongTypeMultiplier_4302_none]
  rfl

/-! ## npc.skill_binding_integrity -/

theorem binding_census_consistent : 9314 + 467 = 9781 := by decide

theorem binding_duplicate_count (rows : List Nat)
    (hrows : rows.length = 9781) (hdistinct : (dedupList rows).length = 9314) :
    duplicateCount rows = 467 := by
  unfold duplicateCount
  omega

theorem binding_duplicate_partition (rows : List Nat) :
    (dedupList rows).length + duplicateCount rows = rows.length :=
  duplicate_partition rows

theorem binding_dedup_nodup (rows : List Nat) : (dedupList rows).Nodup :=
  nodup_dedupList rows

theorem binding_duplicate_single_effect (f : Nat → Nat) (x : Nat) (xs : List Nat) :
    ((dedupList (x :: x :: xs)).map f).sum = ((dedupList (x :: xs)).map f).sum :=
  dedup_effect f x xs

theorem binding_templateLess_skill_count : 465 + 48 = 513 := by decide

theorem petOnlyNpcIds_count : petOnlyNpcIds.length = 2 := by decide

theorem petOnlyNpcIds_nodup : petOnlyNpcIds.Nodup := by decide

/-! ## npc.skill_catalogue_composition -/

theorem mem_mergeCatalogue_iff (a b : List Nat) (x : Nat) :
    x ∈ mergeCatalogue a b ↔ x ∈ a ∨ x ∈ b := by
  unfold mergeCatalogue
  rw [List.mem_append, List.mem_filter]
  constructor
  · intro h
    rcases h with h | ⟨hb, hp⟩
    · exact Or.inl h
    · exact Or.inr hb
  · intro h
    rcases h with h | h
    · exact Or.inl h
    · by_cases ha : x ∈ a
      · exact Or.inl ha
      · refine Or.inr ⟨h, ?_⟩
        simp [ha]

theorem mergeCatalogue_contains_left (a b : List Nat) {x : Nat} (h : x ∈ a) :
    x ∈ mergeCatalogue a b :=
  (mem_mergeCatalogue_iff a b x).mpr (Or.inl h)

theorem mergeCatalogue_contains_right (a b : List Nat) {x : Nat} (h : x ∈ b) :
    x ∈ mergeCatalogue a b :=
  (mem_mergeCatalogue_iff a b x).mpr (Or.inr h)

theorem strongType_subset_catalogue_of_covers (catalogue special : List Nat)
    (h : ∀ x ∈ strongTypeSkillIds, x ∈ catalogue) :
    ∀ x ∈ strongTypeSkillIds, x ∈ mergeCatalogue catalogue special := by
  intro x hx
  exact mergeCatalogue_contains_left catalogue special (h x hx)

theorem catalogue_composition_audit :
    (465 + 48 = 513) ∧ specialPetSkillRows.length = 7 ∧ specialPetSkillRows.Nodup := by
  decide

theorem catalogue_strong_subset :
    strongTypeSkillIds ⊆ mergeCatalogue strongTypeSkillIds specialPetSkillRows := by
  intro x hx
  exact mergeCatalogue_contains_left _ _ hx

/-! ## npc.ai_type_assignment -/

theorem resolveAiType_explicit (t d : AiType) : resolveAiType (some t) d = t := rfl

theorem resolveAiType_derived (d : AiType) : resolveAiType none d = d := rfl

theorem aiCensus_total_audit : 4169 + 1337 + 253 + 103 + 1 = 5863 := by decide

theorem aiCensus_coverage_audit : 3421 + 321 = 3742 := by decide

theorem aiCensus_uncovered_audit : 3742 - 3421 = 321 := by decide

theorem aiTypeCatalogue_count : aiTypeCatalogue.length = 5 := by decide

theorem aiTypeCatalogue_nodup : aiTypeCatalogue.Nodup := by decide

theorem ai_explicit_vs_derived (t d : AiType) :
    resolveAiType (some t) d = t ∧ resolveAiType none d = d := by
  exact ⟨resolveAiType_explicit t d, resolveAiType_derived d⟩

/-! ## npc.quest_npc_availability -/

theorem disabledQuestIds_length : disabledQuestIds.length = 16 := by decide

theorem disabledQuest_partition :
    disabledQuestIds.length = 16 ∧ stillMissingQuests.length = 12 ∧
      partlyStaleQuests.length = 1 ∧ staleDisabledQuests.length = 3 ∧
      stillMissingQuests.length + partlyStaleQuests.length + staleDisabledQuests.length = 16 ∧
      (stillMissingQuests ++ partlyStaleQuests ++ staleDisabledQuests).Nodup := by decide

theorem disabledQuestIds_covered :
    disabledQuestIds.all (fun x =>
      decide (x ∈ stillMissingQuests ∨ x ∈ partlyStaleQuests ∨ x ∈ staleDisabledQuests)) = true := by
  decide

theorem disabled_quests_covered (x : Nat) (hx : x ∈ disabledQuestIds) :
    x ∈ stillMissingQuests ∨ x ∈ partlyStaleQuests ∨ x ∈ staleDisabledQuests := by
  have h := List.all_eq_true.mp disabledQuestIds_covered x hx
  exact of_decide_eq_true h

theorem liveQuestNpc_closure_iff (refs templates spawns : List Nat) :
    (missingRefs refs templates = [] ∧ missingRefs refs spawns = []) ↔
      (∀ r, r ∈ refs → r ∈ templates) ∧ (∀ r, r ∈ refs → r ∈ spawns) := by
  rw [missingRefs_eq_nil_iff, missingRefs_eq_nil_iff]

theorem liveQuestNpc_closed_of_zero_missing (refs templates spawns : List Nat)
    (ht : (missingRefs refs templates).length = 0)
    (hs : (missingRefs refs spawns).length = 0) :
    (∀ r, r ∈ refs → r ∈ templates) ∧ (∀ r, r ∈ refs → r ∈ spawns) := by
  have ht' : missingRefs refs templates = [] := List.length_eq_zero_iff.mp ht
  have hs' : missingRefs refs spawns = [] := List.length_eq_zero_iff.mp hs
  exact (liveQuestNpc_closure_iff refs templates spawns).mp ⟨ht', hs'⟩

theorem chest7989_quest_exclusive : 7989 ∈ questExclusiveNpcIds := by decide

/-! ## npc.spawn_catalogue_integrity -/

theorem spawnCatalogue_closure_iff (fs : List SpawnFile) (templates : List Nat) :
    missingTemplateDefs fs templates = [] ↔
      ∀ d, d ∈ catalogueDefs fs → d.selfId ∈ templates := by
  unfold missingTemplateDefs
  rw [List.filter_eq_nil_iff]
  constructor
  · intro h d hd
    by_cases hc : d.selfId ∈ templates
    · exact hc
    · have h2 := h d hd
      have h3 : (!decide (d.selfId ∈ templates)) = true := by simp [hc]
      rw [h3] at h2
      exact absurd rfl h2
  · intro h d hd
    simp [h d hd]

theorem spawnCatalogue_closed_of_missing_zero (fs : List SpawnFile) (templates : List Nat)
    (h : missingTemplateDefs fs templates = []) :
    ∀ d, d ∈ catalogueDefs fs → d.selfId ∈ templates :=
  (spawnCatalogue_closure_iff fs templates).mp h

theorem spawnCensus_audit :
    censusAreas spawnCensus = 3337 ∧ censusDefs spawnCensus = 10320 ∧
      censusInstances spawnCensus = 22348 ∧ spawnCensus.length = 9 := by decide

theorem spawn_files_and_synthetic_audit :
    (10 = 9 + 1) ∧ (4 + 28 = 32) := by decide

theorem catalogueDefs_nil : catalogueDefs [] = [] := rfl

theorem catalogueDefs_cons (f : SpawnFile) (fs : List SpawnFile) :
    catalogueDefs (f :: fs) = fileDefs f ++ catalogueDefs fs := by
  simp [catalogueDefs]

/-! ## npc.quest_content_bindings -/

theorem questContent_census_audit :
    questContentNpcCount = 28 ∧ questContentSpawnCount = 27 ∧
      questNpcTemplateCount = 8 ∧ questNpcSkillRowCount = 20 ∧
      questNpcRewardCount = 8 ∧ wolfQuizQuestionCount = 14 ∧
      wolfQuizTutorialCount = 3 := by decide

theorem questNpcRewardItems_audit :
    questNpcRewardItemCensus.total = 39 ∧ questNpcRewardItemCensus.resolved = 39 ∧
      questNpcRewardItemCensus.missing = 0 := by decide

theorem questNpcRewardItems_closed :
    questNpcRewardItemCensus.resolved = questNpcRewardItemCensus.total :=
  refCensus_closed_resolved_eq_total questNpcRewardItemCensus
    (by decide) (by decide)

theorem chest7989_binding_audit :
    chest7989TemplatePresent = true ∧ chest7989StaticSpawn = false ∧
      chest7989QuestId = 340 := by decide

theorem recipeSourceRefs_gap : (61 + 62 = 123) ∧ (123 - 62 = 61) := by decide

/-! ## npc.dynamic_service_npcs -/

theorem serviceNpcIds_count : serviceOverlayIds.length = 3 := by decide

theorem serviceNpcIds_nodup : serviceOverlayIds.Nodup := by decide

theorem serviceNpcIds_membership :
    8126 ∈ serviceOverlayIds ∧ 90001 ∈ serviceOverlayIds ∧ 90002 ∈ serviceOverlayIds := by
  decide

theorem serviceNpc_gap_total : 3782 + serviceOverlayIds.length = 3785 := by decide

theorem lateTown_ziggurat_audit :
    lateTownGatekeeperIds.length = 4 ∧ zigguratGatekeeperCount = 28 ∧
      syntheticGatekeeperCount = 32 ∧
      lateTownGatekeeperIds.length + zigguratGatekeeperCount = syntheticGatekeeperCount := by
  decide

theorem serviceNpc_missing_census :
    (missingFromPresence serviceOverlayIds (fun _ => false)).length = 3 := by
  apply serviceOverlay_missing_census (fun _ => false)
  intro id _
  rfl

/-! ## quest.authored_reward_data -/

theorem diverges_iff (a b : ReferenceReward) :
    diverges a b = true ↔
      a.exp ≠ b.exp ∨ a.sp ≠ b.sp ∨ a.adena ≠ b.adena ∨ a.itemIds ≠ b.itemIds := by
  unfold diverges
  simp only [Bool.or_eq_true, decide_eq_true_eq]
  grind

theorem divergence_Q003 : diverges authoredQ003.mobius authoredQ003.lisvus = true := by decide

theorem divergence_Q215 : diverges authoredQ215.mobius authoredQ215.lisvus = true := by decide

theorem divergence_Q216 : diverges authoredQ216.mobius authoredQ216.lisvus = true := by decide

theorem divergence_Q402 : diverges authoredQ402.mobius authoredQ402.lisvus = true := by decide

theorem no_divergence_Q303 : diverges authoredQ303Ref authoredQ303Ref = false := by decide

theorem no_divergence_Q401 : diverges authoredQ401Ref authoredQ401Ref = false := by decide

theorem authoredAudit_rows_valid :
    authoredAuditRows.all (fun r => r.recorded == diverges r.mobius r.lisvus) = true := by
  decide

theorem authoredAudit_count : authoredAuditRows.length = 12 := by decide

theorem authoredAudit_divergence_rows :
    (authoredAuditRows.filter (fun r => r.recorded)).length = 4 ∧
      (authoredAuditRows.filter (fun r => !r.recorded)).length = 8 := by decide

theorem firstProfessionFamily_count :
    firstProfessionQuestIds.length = 18 ∧
      (firstProfessionQuestIds.filter (fun q => q ≠ 401)).length = 17 ∧
      402 ∈ firstProfessionQuestIds := by decide

theorem q402_reward :
    authoredQ402.reward.exp = 3200 ∧ authoredQ402.reward.sp = some 1500 ∧
      authoredQ402.reward.adena = 0 ∧ authoredQ402.reward.itemIds = [1161] := by
  decide

theorem q402Sp_known :
    q402Sp 3 = 1500 ∧ q402Sp 4 = 3420 ∧ q402Sp 5 = 5340 ∧ q402Sp 6 = 7260 := by
  decide

theorem q402Sp_bounds {coins : Nat} (h3 : q402MinCoins ≤ coins) (h6 : coins ≤ q402MaxCoins) :
    1500 ≤ q402Sp coins ∧ q402Sp coins ≤ 7260 := by
  unfold q402Sp q402MinCoins q402MaxCoins at *
  omega

theorem q402Sp_monotone {a b : Nat} (ha : q402MinCoins ≤ a) (hab : a ≤ b) (hb : b ≤ q402MaxCoins) :
    q402Sp a ≤ q402Sp b := by
  unfold q402Sp q402MinCoins q402MaxCoins at *
  omega

theorem items_not_rate_scaled (rate : Rat) (r : AuthoredReward) :
    (scaleAdenaOnly rate r).itemIds = r.itemIds := rfl

theorem exp_not_rate_scaled (rate : Rat) (r : AuthoredReward) :
    (scaleAdenaOnly rate r).exp = r.exp := rfl

theorem sp_not_rate_scaled (rate : Rat) (r : AuthoredReward) :
    (scaleAdenaOnly rate r).sp = r.sp := rfl

/-! ## quest.third_profession_routes -/

theorem thirdProfession_constants :
    thirdProfessionQuestId = 1001 ∧ thirdProfessionMinLevel = 76 := by decide

theorem lookupParent_sound (t : List (Nat × Nat)) (q c : Nat)
    (h : lookupParent t q = some c) : (q, c) ∈ t := by
  induction t with
  | nil => simp [lookupParent] at h
  | cons p rest ih =>
    rcases p with ⟨a, b⟩
    by_cases heq : a = q
    · have hb : b = c := by simpa [lookupParent, heq] using h
      subst hb
      simp [heq]
    · have h' : lookupParent rest q = some c := by simpa [lookupParent, heq] using h
      have hmem := ih h'
      simp [hmem]

theorem lookupClass_sound (t : List (Nat × Nat)) (q p : Nat)
    (h : lookupClass t q = some p) : (p, q) ∈ t := by
  induction t with
  | nil => simp [lookupClass] at h
  | cons p' rest ih =>
    rcases p' with ⟨a, b⟩
    by_cases heq : b = q
    · have ha : a = p := by simpa [lookupClass, heq] using h
      subst ha
      simp [heq]
    · have h' : lookupClass rest q = some p := by simpa [lookupClass, heq] using h
      have hmem := ih h'
      simp [hmem]

theorem routesRoundTrip_true : routesRoundTrip thirdProfessionRoutes = true := by decide

theorem thirdProfessionRoutes_bijective :
    thirdProfessionRoutes.length = 31 ∧
      (thirdProfessionRoutes.map Prod.fst).Nodup ∧
      (thirdProfessionRoutes.map Prod.snd).Nodup ∧
      routesRoundTrip thirdProfessionRoutes = true := by decide

theorem route_lookup_parent (p : Nat × Nat) (hp : p ∈ thirdProfessionRoutes) :
    lookupParent thirdProfessionRoutes p.1 = some p.2 := by
  have h := List.all_eq_true.mp routesRoundTrip_true p hp
  simp only [Bool.and_eq_true, beq_iff_eq] at h
  exact h.1

theorem route_lookup_class (p : Nat × Nat) (hp : p ∈ thirdProfessionRoutes) :
    lookupClass thirdProfessionRoutes p.2 = some p.1 := by
  have h := List.all_eq_true.mp routesRoundTrip_true p hp
  simp only [Bool.and_eq_true, beq_iff_eq] at h
  exact h.2

theorem route_parent2 : lookupParent thirdProfessionRoutes 2 = some 88 := by decide

theorem thirdProfessionReady_iff (et t c k fs fc : Nat) :
    thirdProfessionReady et t c k fs fc = true ↔ t = et ∧ c = fs ∧ k = fc := by
  unfold thirdProfessionReady
  simp [decide_eq_true_eq, and_assoc]

theorem thirdProfessionReady_ready : thirdProfessionReady 2 2 10 10 10 10 = true := by decide

theorem thirdProfessionReady_wrongTarget : thirdProfessionReady 2 3 10 10 10 10 = false := by decide

theorem thirdProfessionReady_countShort : thirdProfessionReady 2 2 10 9 10 10 = false := by decide

theorem thirdProfessionReady_countOver : thirdProfessionReady 2 2 10 11 10 10 = false := by decide

theorem thirdProfessionReady_condShort : thirdProfessionReady 2 2 9 10 10 10 = false := by decide

theorem thirdProfessionReady_condOver : thirdProfessionReady 2 2 11 10 10 10 = false := by decide

theorem thirdProfessionReady_nonstandard : thirdProfessionReady 2 2 5 5 5 5 = true := by decide

theorem thirdProfessionReady_requires_exact_count (et t c k fs fc : Nat) (hk : k ≠ fc) :
    thirdProfessionReady et t c k fs fc = false := by
  cases h : thirdProfessionReady et t c k fs fc with
  | false => rfl
  | true =>
    have := (thirdProfessionReady_iff et t c k fs fc).mp h
    exact absurd this.2.2 hk

theorem thirdProfessionLevelGate_iff (level : Nat) :
    thirdProfessionLevelGate level = true ↔ 76 ≤ level := by
  unfold thirdProfessionLevelGate thirdProfessionMinLevel
  simp [decide_eq_true_eq]

theorem thirdProfessionLevelGate_76 : thirdProfessionLevelGate 76 = true := by decide

theorem thirdProfessionLevelGate_75 : thirdProfessionLevelGate 75 = false := by decide

/-! ## quest.recipe_field_contract -/

theorem recipeSourceQuests_count : recipeSourceQuestIds.length = 11 := by decide

theorem recipeSourceQuests_nodup : recipeSourceQuestIds.Nodup := by decide

theorem recipeContractIds_count : recipeContractIds.length = 7 ∧ recipeContractIds.Nodup := by decide

theorem recipeContractSources_count :
    recipeContractSourceQuests.length = 7 ∧ recipeContractSourceQuests.Nodup := by decide

theorem recipeContractSources_subset_check :
    recipeContractSourceQuests.all (fun q => decide (q ∈ recipeSourceQuestIds)) = true := by
  decide

theorem recipeContractSources_subset (q : Nat) (hq : q ∈ recipeContractSourceQuests) :
    q ∈ recipeSourceQuestIds := by
  have h := List.all_eq_true.mp recipeContractSources_subset_check q hq
  exact of_decide_eq_true h

theorem recipeRefCensus_consistent : recipeRefCensus.Consistent = true := by decide

theorem recipeRefCensus_gap :
    recipeRefCensus.missing = 62 ∧ recipeRefCensus.resolved = 61 ∧
      recipeRefCensus.total = 123 := by decide

theorem recipeRefCensus_not_closed :
    recipeRefCensus.Consistent = true ∧ recipeRefCensus.missing ≠ 0 := by decide

theorem recipeCanStart_iff (level minLevel : Nat) (prior requiredPrior : Option Nat) :
    recipeCanStart level minLevel prior requiredPrior = true ↔
      minLevel ≤ level ∧ (requiredPrior = none ∨ prior = requiredPrior) := by
  unfold recipeCanStart
  cases requiredPrior with
  | none => simp [decide_eq_true_eq]
  | some r => simp [decide_eq_true_eq]

theorem recipeCanStart_eligible : recipeCanStart 60 60 none none = true := by decide

theorem recipeCanStart_needsPrior :
    recipeCanStart 70 70 (some 1012) (some 1012) = true ∧
      recipeCanStart 70 70 none (some 1012) = false := by decide

theorem recipeCanStart_levelTooLow : recipeCanStart 59 60 none none = false := by decide

theorem capacity_messages_known :
    capacityMessage "quest_reward_slots" =
        some "Make room in your inventory to collect the recipe." ∧
      capacityMessage "quest_reward_weight" =
        some "Lighten your load to collect the recipe." ∧
      capacityMessage "quest_reward_stack" =
        some "Your stack of this recipe is full. Clear room in the stack to collect it." ∧
      capacityMessage "other" = none := by decide

end C4Spec.Proofs.DataSchema
