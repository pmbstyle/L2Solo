import C4Spec.Clan

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Clan

open C4Spec.Clan

/-! Clean-room proofs for the clan, clan-war and alliance rules. Every theorem
is audited in `C4Spec/CheckAxioms.lean`. -/

theorem memberLimit_zero : memberLimit 0 = 10 := by decide
theorem memberLimit_negative : memberLimit (-3) = 10 := by decide
theorem memberLimit_one : memberLimit 1 = 15 := by decide
theorem memberLimit_two : memberLimit 2 = 20 := by decide
theorem memberLimit_three : memberLimit 3 = 30 := by decide
theorem memberLimit_four : memberLimit 4 = 40 := by decide
theorem memberLimit_five : memberLimit 5 = 40 := by decide
theorem memberLimit_bounds (level : Int) : 10 ≤ memberLimit level ∧ memberLimit level ≤ 40 := by
  unfold memberLimit
  split
  · omega
  · split
    · omega
    · split
      · omega
      · split <;> omega

theorem joinCooldownMs_eq : joinCooldownMs = 86400000 := rfl
theorem joinCooldownMs_hours : joinCooldownMs = 24 * 60 * 60 * 1000 := rfl

theorem cpAll_eq : cpAll = 2047 := rfl
theorem cpAll_eq_pow : cpAll = 2 ^ 11 - 1 := by decide
theorem maskPrivileges_le (raw : Nat) : maskPrivileges raw ≤ cpAll := by
  unfold maskPrivileges cpAll
  have h := Nat.mod_lt raw (by decide : 0 < 2048)
  omega
theorem maskPrivileges_idempotent (raw : Nat) : maskPrivileges (maskPrivileges raw) = maskPrivileges raw := by
  unfold maskPrivileges
  have h : raw % 2048 < 2048 := Nat.mod_lt raw (by decide : 0 < 2048)
  rw [Nat.mod_eq_of_lt h]

theorem levelSp_zero : levelSp 0 = 30000 := rfl
theorem levelSp_one : levelSp 1 = 150000 := rfl
theorem levelSp_two : levelSp 2 = 500000 := rfl
theorem levelSp_three : levelSp 3 = 1400000 := rfl
theorem levelSp_four : levelSp 4 = 3500000 := rfl
theorem levelSp_cap (level : Nat) (h : 5 ≤ level) : levelSp level = 0 := by
  unfold levelSp
  split <;> omega
theorem levelAdena_zero : levelAdena 0 = 650000 := rfl
theorem levelAdena_one : levelAdena 1 = 2500000 := rfl
theorem levelAdena_two : levelAdena 2 = 0 := rfl
theorem levelProofItem_two : levelProofItem 2 = some 1419 := rfl
theorem levelProofItem_three : levelProofItem 3 = some 3874 := rfl
theorem levelProofItem_four : levelProofItem 4 = some 3870 := rfl
theorem levelProofItem_zero : levelProofItem 0 = none := rfl
theorem maxClanLevel_eq : maxClanLevel = 5 := rfl
theorem levelCost_above_cap (level : Nat) (h : 5 ≤ level) :
    levelSp level = 0 ∧ levelAdena level = 0 ∧ levelProofItem level = none := by
  refine ⟨levelSp_cap level h, ?_, ?_⟩
  · unfold levelAdena
    split <;> (try omega) <;> rfl
  · unfold levelProofItem
    split <;> (try omega) <;> rfl

theorem nameValid_alpha : nameValid [65, 108, 112, 104, 97, 48, 49] = true := by decide
theorem nameValid_too_short : nameValid [65] = false := by decide
theorem nameValid_too_long : nameValid [65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79, 80, 81] = false := by decide
theorem nameValid_invalid_char : nameValid [65, 66, 95, 67] = false := by decide
theorem nameValid_space_invalid : nameValid [65, 32, 66] = false := by decide
theorem nameValid_implies_length {units : List Nat} (h : nameValid units = true) :
    2 ≤ units.length ∧ units.length ≤ 16 := by
  unfold nameValid nameLengthValid at h
  simp at h
  exact h.1
theorem nameValid_implies_ascii {units : List Nat} (h : nameValid units = true) :
    nameCharsValid units = true := by
  unfold nameValid at h
  simp at h
  exact h.2
theorem nameLengthValid_two : nameLengthValid 2 = true := by decide
theorem nameLengthValid_sixteen : nameLengthValid 16 = true := by decide
theorem nameLengthValid_seventeen : nameLengthValid 17 = false := by decide
theorem asciiAlnum_digit : asciiAlnum 48 = true ∧ asciiAlnum 57 = true := by decide
theorem asciiAlnum_upper : asciiAlnum 65 = true ∧ asciiAlnum 90 = true := by decide
theorem asciiAlnum_lower : asciiAlnum 97 = true ∧ asciiAlnum 122 = true := by decide
theorem asciiAlnum_punct : asciiAlnum 95 = false := by decide

theorem warBits_neutral : warBits false false = 0 := rfl
theorem warBits_incoming_only : warBits false true = 0 := rfl
theorem warBits_outgoing : warBits true false = warDeclaredBit := by decide
theorem warBits_mutual : warBits true true = warDeclaredBit + warMutualBit := by decide
theorem warBits_outgoing_eq : warBits true false = 65536 := by decide
theorem warBits_mutual_eq : warBits true true = 98304 := by decide
theorem warBits_no_nondeclaration (outgoing incoming : Bool) :
    bitSet (warBits outgoing incoming) warNonDeclarationBit = false := by
  cases outgoing <;> cases incoming <;> decide
theorem warBits_declared_set (outgoing incoming : Bool) (h : outgoing = true) :
    bitSet (warBits outgoing incoming) warDeclaredBit = true := by
  subst h; cases incoming <;> decide
theorem warBits_mutual_set (outgoing incoming : Bool) (h : outgoing = true) (h2 : incoming = true) :
    bitSet (warBits outgoing incoming) warMutualBit = true := by
  subst h; subst h2; decide

theorem warRelationName_neutral : warRelationName false false = "neutral" := rfl
theorem warRelationName_outgoing : warRelationName true false = "outgoing" := rfl
theorem warRelationName_incoming : warRelationName false true = "incoming" := rfl
theorem warRelationName_mutual : warRelationName true true = "mutual" := rfl

theorem warRevision_eq_max (outRev inRev : Nat) : warRevision outRev inRev = max outRev inRev := rfl
theorem warRevision_ge_left (outRev inRev : Nat) : outRev ≤ warRevision outRev inRev := by
  unfold warRevision; exact Nat.le_max_left _ _
theorem warRevision_ge_right (outRev inRev : Nat) : inRev ≤ warRevision outRev inRev := by
  unfold warRevision; exact Nat.le_max_right _ _

theorem sameAlliance_zero_left (ally : Nat) : sameAlliance 0 ally = false := by
  unfold sameAlliance; simp
theorem sameAlliance_same (ally : Nat) : sameAlliance ally ally = (0 < ally) := by
  unfold sameAlliance
  cases ally with
  | zero => decide
  | succ n => simp
theorem sameAlliance_blocks_war (allyA allyB : Nat) (h : sameAlliance allyA allyB = true) :
    allyA ≠ 0 ∧ allyA = allyB := by
  unfold sameAlliance at h
  simp at h
  exact ⟨Nat.ne_of_gt h.1, h.2⟩

theorem warDeclarationAllowed_implies_level {sameClan sameAllied dissolving hasPrivilege : Bool}
    {dl tl oc : Nat} (h : warDeclarationAllowed sameClan sameAllied dissolving hasPrivilege dl tl oc = true) :
    3 ≤ dl := by
  unfold warDeclarationAllowed at h
  simp at h
  exact h.1.2.1
theorem warDeclarationAllowed_implies_target_level {sameClan sameAllied dissolving hasPrivilege : Bool}
    {dl tl oc : Nat} (h : warDeclarationAllowed sameClan sameAllied dissolving hasPrivilege dl tl oc = true) :
    3 ≤ tl := by
  unfold warDeclarationAllowed at h
  simp at h
  exact h.1.2.2
theorem warDeclarationAllowed_implies_limit {sameClan sameAllied dissolving hasPrivilege : Bool}
    {dl tl oc : Nat} (h : warDeclarationAllowed sameClan sameAllied dissolving hasPrivilege dl tl oc = true) :
    oc < 30 := by
  unfold warDeclarationAllowed at h
  simp at h
  exact h.2
theorem warDeclarationAllowed_implies_not_allied {sameClan sameAllied dissolving hasPrivilege : Bool}
    {dl tl oc : Nat} (h : warDeclarationAllowed sameClan sameAllied dissolving hasPrivilege dl tl oc = true) :
    sameAllied = false := by
  unfold warDeclarationAllowed at h
  simp at h
  exact h.1.1.1.1.2
theorem warDeclarationAllowed_implies_not_dissolving {sameClan sameAllied dissolving hasPrivilege : Bool}
    {dl tl oc : Nat} (h : warDeclarationAllowed sameClan sameAllied dissolving hasPrivilege dl tl oc = true) :
    dissolving = false := by
  unfold warDeclarationAllowed at h
  simp at h
  exact h.1.1.1.2
theorem warDeclarationAllowed_implies_privilege {sameClan sameAllied dissolving hasPrivilege : Bool}
    {dl tl oc : Nat} (h : warDeclarationAllowed sameClan sameAllied dissolving hasPrivilege dl tl oc = true) :
    hasPrivilege = true := by
  unfold warDeclarationAllowed at h
  simp at h
  exact h.1.1.2
theorem warDeclarationAllowed_manual_no_member_min :
    warDeclarationAllowed false false false true 3 3 0 = true := by decide

theorem warCanWage_iff (members : Nat) : warCanWage members = true ↔ 15 ≤ members := by
  unfold warCanWage; simp
theorem warCanWage_fifteen : warCanWage 15 = true := by decide
theorem warCanWage_fourteen : warCanWage 14 = false := by decide

theorem outgoingDeclarationQuarters_iff (outgoing : Bool) :
    outgoingDeclarationQuarters outgoing = true ↔ outgoing = true := by
  unfold outgoingDeclarationQuarters; simp
theorem outgoingDeclarationQuarters_true : outgoingDeclarationQuarters true = true := rfl
theorem outgoingDeclarationQuarters_false : outgoingDeclarationQuarters false = false := rfl

end C4Spec.Proofs.Clan
