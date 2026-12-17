import C4Spec.Summons

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Summons

open C4Spec.Summons
open C4Spec.Rewards
open C4Spec.Rounding

/-! Clean-room proofs for the servitor summon catalog/validation/control map
    and the pet/cubic slots, skills, durations and item mapping. -/

/-! ### Servitor lifecycle -/

theorem summon_lookup_1111 :
    (lookupSummon 1111).map (fun d => (d.name, d.mp, d.itemId, d.itemCount)) =
      some ("Summon Kat the Cat", 39, 1458, 3) := by
  decide

theorem summon_lookup_1129 :
    (lookupSummon 1129).map (fun d => (d.name, d.mp, d.itemId, d.itemCount)) =
      some ("Summon Reanimated Man", 78, 1459, 2) := by
  decide

theorem summon_lookup_1276 :
    (lookupSummon 1276).map (fun d => (d.name, d.mp, d.itemId, d.itemCount)) =
      some ("Summon Kai the Cat", 70, 1459, 1) := by
  decide

theorem summon_lookup_1277 :
    (lookupSummon 1277).map (fun d => (d.name, d.mp, d.itemId, d.itemCount)) =
      some ("Summon Unicorn Merrow", 70, 1459, 1) := by
  decide

theorem summon_lookup_1278 :
    (lookupSummon 1278).map (fun d => (d.name, d.mp, d.itemId, d.itemCount)) =
      some ("Summon Soulless", 70, 1459, 1) := by
  decide

theorem summon_lookup_1334 :
    (lookupSummon 1334).map (fun d => (d.name, d.mp, d.itemId, d.itemCount)) =
      some ("Summon Cursed Man", 103, 1459, 1) := by
  decide

theorem summon_lookup_missing : lookupSummon 9999 = none := by
  decide

theorem summon_catalog_ids :
    summonDefs.map (fun d => d.skillId) = [1111, 1129, 1276, 1277, 1278, 1334] := by
  decide

theorem summon_catalog_costs_positive :
    summonDefs.all (fun d => 0 < d.itemCount && 0 < d.mp) = true := by
  decide

theorem control_opcodes_known :
    controlOpcodes "follow" = [15, 21] ∧ controlOpcodes "stop" = [17, 23] ∧
      controlOpcodes "move" = [52] ∧ controlOpcodes "unsummon" = [53, 54] ∧
      controlOpcodes "dance" = [] ∧
      summonSkillActionRange = [32, 48, 1000, 1017] ∧
      summonAttackModePortable = false := by
  decide

theorem control_opcodes_disjoint :
    (controlOpcodes "follow" = controlOpcodes "stop") = false ∧
      (controlOpcodes "follow" = controlOpcodes "unsummon") = false ∧
      (controlOpcodes "stop" = controlOpcodes "unsummon") = false ∧
      (controlOpcodes "move" = controlOpcodes "follow") = false := by
  decide

theorem validateSummon_known :
    validateSummon true false true false = true ∧
      validateSummon true true true false = false ∧
      validateSummon false false true false = false ∧
      validateSummon true false false false = false ∧
      validateSummon true false true true = false := by
  decide

theorem validateSummon_iff (a b c d : Bool) :
    validateSummon a b c d = true ↔ a = true ∧ b = false ∧ c = true ∧ d = false := by
  unfold validateSummon
  constructor
  · intro h
    simp only [Bool.and_eq_true_iff, Bool.not_eq_true'] at h
    rcases h with ⟨⟨⟨ha, hb⟩, hc⟩, hd⟩
    exact ⟨ha, by simpa using hb, hc, by simpa using hd⟩
  · rintro ⟨ha, hb, hc, hd⟩
    simp [ha, hb, hc, hd]

theorem cubic_rejected (a b c : Bool) : validateSummon a b c true = false := by
  unfold validateSummon; simp

theorem follow_from_active : applyAction .active "follow" = .following := rfl

theorem stop_from_active : applyAction .active "stop" = .stopped := rfl

theorem unsummon_clears (p : ServitorPhase) : applyAction p "unsummon" = .absent := by
  cases p <;> rfl

theorem absent_ignores_action (a : String) : applyAction .absent a = .absent := rfl

theorem move_preserves_phase (p : ServitorPhase) : applyAction p "move" = p := by
  cases p <;> rfl

theorem follow_idempotent : applyAction .following "follow" = .following := rfl

theorem control_absent_disabled (a : String) : controlEnabled .absent a = false := by
  unfold controlEnabled; simp

theorem control_active_follow : controlEnabled .following "follow" = true := by
  decide

theorem control_unknown_disabled (p : ServitorPhase) : controlEnabled p "dance" = false := by
  unfold controlEnabled actionKnown; cases p <;> decide

/-! ### Pet and cubic -/

theorem cubicSlots_eq (m : Nat) : cubicSlots m = m + 1 := by
  unfold cubicSlots
  exact Nat.max_eq_right (by omega)

theorem cubicSlots_known :
    cubicSlots 0 = 1 ∧ cubicSlots 1 = 2 ∧ cubicSlots 2 = 3 ∧
      cubicSlots 3 = 4 ∧ cubicSlots 5 = 6 := by
  decide

theorem cubicSlots_ge_one (m : Nat) : 1 ≤ cubicSlots m := by
  rw [cubicSlots_eq]; omega

theorem cubicSlots_mono (m1 m2 : Nat) (h : m1 ≤ m2) : cubicSlots m1 ≤ cubicSlots m2 := by
  rw [cubicSlots_eq, cubicSlots_eq]; omega

theorem cubicSkills_known :
    cubicSkillsFor 1 = [4049] ∧ cubicSkillsFor 2 = [4050] ∧
      cubicSkillsFor 3 = [4051] ∧ cubicSkillsFor 4 = [4052] ∧
      cubicSkillsFor 5 = [4053, 4054, 4055] ∧ cubicSkillsFor 6 = [4164] ∧
      cubicSkillsFor 7 = [4165] ∧ cubicSkillsFor 8 = [4166] ∧
      cubicSkillsFor 0 = [] ∧ cubicSkillsFor 9 = [] := by
  decide

theorem cubicTypes_complete :
    cubicSkillIds.map (fun p => p.1) = [1, 2, 3, 4, 5, 6, 7, 8] := by
  decide

theorem cubicBuff_known :
    cubicBuffMs 1 = 0 ∧ cubicBuffMs 3 = 0 ∧ cubicBuffMs 4 = 30000 ∧
      cubicBuffMs 5 = 120000 ∧ cubicBuffMs 6 = 120000 ∧
      cubicBuffMs 7 = 15000 ∧ cubicBuffMs 8 = 9000 ∧ cubicBuffMs 9 = 0 := by
  decide

theorem petItemSkill_none (id : Nat) : petItemSkill id = none := by
  unfold petItemSkill; split <;> rfl

theorem petItemSkillIds_known :
    petItemSkillIds = [2046, 2048, 2063, 2101, 2102, 2180, 2188, 2189] ∧
      petItemSkillIds.map petItemSkill = [none, none, none, none, none, none, none, none] := by
  decide

end C4Spec.Proofs.Summons
