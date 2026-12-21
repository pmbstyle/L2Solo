import C4Spec.Content
import C4Spec.Proofs.DataSchema

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Content

open C4Spec.Content C4Spec.DataSchema C4Spec.Proofs.DataSchema

/-! Clean-room proofs for the D7 content-audit invariants. Every theorem is
audited in `C4Spec/CheckAxioms.lean`. -/

/-! ## content.cross_reference_integrity -/

theorem crossReference_closure_audit :
    crossReferenceAudit.questNpcRefs.missing = 0 ∧
      crossReferenceAudit.spawnDefs.missing = 0 ∧
      crossReferenceAudit.strongType.missing = 0 ∧
      crossReferenceAudit.questNpcRewardRefs.missing = 0 ∧
      crossReferenceAudit.questNpcRefs.Consistent = true ∧
      crossReferenceAudit.spawnDefs.Consistent = true ∧
      crossReferenceAudit.strongType.Consistent = true ∧
      crossReferenceAudit.questNpcRewardRefs.Consistent = true := by decide

theorem crossReference_resolved_eq_total :
    crossReferenceAudit.questNpcRefs.resolved = crossReferenceAudit.questNpcRefs.total ∧
      crossReferenceAudit.spawnDefs.resolved = crossReferenceAudit.spawnDefs.total ∧
      crossReferenceAudit.strongType.resolved = crossReferenceAudit.strongType.total ∧
      crossReferenceAudit.questNpcRewardRefs.resolved =
        crossReferenceAudit.questNpcRewardRefs.total := by
  refine ⟨?_, ?_, ?_, ?_⟩
  · apply refCensus_closed_resolved_eq_total <;> decide
  · apply refCensus_closed_resolved_eq_total <;> decide
  · apply refCensus_closed_resolved_eq_total <;> decide
  · apply refCensus_closed_resolved_eq_total <;> decide

theorem crossReference_gaps :
    crossReferenceAudit.recipeRefs.missing = 62 ∧
      crossReferenceAudit.recipeRefs.resolved = 61 ∧
      crossReferenceAudit.recipeRefs.total = 123 ∧
      crossReferenceAudit.skillIdsWithoutNpcTemplate = 48 ∧
      crossReferenceAudit.petOnlyNpcBindings.length = 2 ∧
      crossReferenceAudit.disabledReasonMismatches.length = 4 := by decide

theorem crossReference_recipe_partition :
    crossReferenceAudit.recipeRefs.resolved + crossReferenceAudit.recipeRefs.missing =
      crossReferenceAudit.recipeRefs.total := by decide

theorem crossReference_not_fully_closed :
    crossReferenceAudit.recipeRefs.missing ≠ 0 ∧
      crossReferenceAudit.recipeRefs.Consistent = true := by decide

/-! ## content.hash_manifest -/

theorem isSha256Hex_length (s : String) (h : isSha256Hex s = true) :
    s.length = 64 := by
  unfold isSha256Hex at h
  simp only [Bool.and_eq_true, decide_eq_true_eq] at h
  exact h.1

theorem isSha256Hex_chars (s : String) (h : isSha256Hex s = true) :
    ∀ c, c ∈ s.toList → isHexChar c = true := by
  unfold isSha256Hex at h
  simp only [Bool.and_eq_true] at h
  exact List.all_eq_true.mp h.2

theorem isCommit40_length (s : String) (h : isCommit40 s = true) :
    s.length = 40 := by
  unfold isCommit40 at h
  simp only [Bool.and_eq_true, decide_eq_true_eq] at h
  exact h.1

theorem isHexChar_bounds (c : Char) (h : isHexChar c = true) :
    (48 ≤ c.toNat ∧ c.toNat ≤ 57) ∨ (97 ≤ c.toNat ∧ c.toNat ≤ 102) ∨
      (65 ≤ c.toNat ∧ c.toNat ≤ 70) := by
  unfold isHexChar at h
  simp only [Bool.or_eq_true, Bool.and_eq_true, decide_eq_true_eq] at h
  grind

theorem hashManifest_wellFormed : hashManifestWellFormed = true := by decide

theorem hashManifest_length : contentManifest.length = 13 := by decide

theorem hashManifest_paths_nodup : (contentManifest.map Prod.fst).Nodup := by decide

theorem hashManifest_entries_sha256 :
    contentManifest.all (fun e => isSha256Hex e.2) = true := by decide

theorem hashManifest_entry_sha256 (e : String × String) (he : e ∈ contentManifest) :
    isSha256Hex e.2 = true := by
  have h := List.all_eq_true.mp hashManifest_entries_sha256 e he
  exact h

theorem hashManifest_entry_length (e : String × String) (he : e ∈ contentManifest) :
    e.2.length = 64 :=
  isSha256Hex_length e.2 (hashManifest_entry_sha256 e he)

theorem snapshotCommit_anchor :
    isCommit40 snapshotCommit = true ∧ snapshotCommit.length = 40 := by decide

theorem snapshotCommit_length : snapshotCommit.length = 40 :=
  (snapshotCommit_anchor).2

/-! ## content.audit_coverage -/

theorem coverage_metrics_balanced : coverageMetrics.Balanced = true := by decide

theorem coverage_counts_audit :
    coverageMetrics.liveCovered = 41 ∧ coverageMetrics.activeTotal = 164 ∧
      coverageMetrics.unchecked = 123 ∧ coverageMetrics.strongTypeAudited = 588 ∧
      coverageMetrics.spawnTemplateRowsAudited = 4614 ∧
      coverageMetrics.spawnDefsAudited = 10310 ∧
      coverageMetrics.skillBindingRowsAudited = 9781 ∧
      coverageMetrics.representativeRewardRows = 7 ∧
      coverageMetrics.recipeSourceQuests = 11 ∧
      coverageMetrics.disabledReasonsAudited = 16 := by decide

theorem coverage_affected_ids :
    coverageMetrics.grandBossIds = 12 ∧ coverageMetrics.raidBalanceIds = 586 ∧
      coverageMetrics.missingServiceNpcs = 3 ∧
      coverageMetrics.grandBossIds + 586 + coverageMetrics.missingServiceNpcs = 601 ∧
      (179 + 407 = 586) := by decide

theorem coverage_unchecked_ledger :
    coverageMetrics.unchecked = 123 ∧ coverageMetrics.uncheckedLedger.length = 4 ∧
      coverageMetrics.perQuestScriptsModeled = 0 := by decide

theorem auditComplete_iff (m : CoverageMetrics) :
    auditComplete m = true ↔
      m.unchecked = 0 ∧ m.perQuestScriptsModeled = m.activeTotal := by
  unfold auditComplete
  simp [decide_eq_true_eq]

theorem coverage_currently_incomplete : auditComplete coverageMetrics = false := by decide

theorem auditComplete_false_of_unchecked (m : CoverageMetrics) (h : 0 < m.unchecked) :
    auditComplete m = false := by
  cases hc : auditComplete m with
  | false => rfl
  | true =>
    have := (auditComplete_iff m).mp hc
    omega

theorem coverage_not_complete_unchecked :
    coverageMetrics.unchecked ≠ 0 ∧ auditComplete coverageMetrics = false := by decide

end C4Spec.Proofs.Content
