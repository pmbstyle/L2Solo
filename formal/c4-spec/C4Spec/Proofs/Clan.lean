import C4Spec.Clan
import C4Spec.PvpParty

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

theorem joinCooldownMs_eq : joinCooldownMs = 432000000 := rfl
theorem joinCooldownMs_hours : joinCooldownMs = 120 * 60 * 60 * 1000 := rfl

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
theorem warDeclarationAllowed_core_ok :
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

/-! ## Clan lifecycle: member limit, creation, cooldowns -/

theorem memberLimitOpt_none : memberLimitOpt none = 40 := rfl
theorem memberLimitOpt_some (level : Int) : memberLimitOpt (some level) = memberLimit level := rfl

theorem memberLimit_of_le_zero {level : Int} (h : level ≤ 0) : memberLimit level = 10 := by
  unfold memberLimit; simp [h]

theorem memberLimit_of_four_le {level : Int} (h : 4 ≤ level) : memberLimit level = 40 := by
  unfold memberLimit
  have h0 : ¬ (level ≤ 0) := by omega
  have h1 : level ≠ 1 := by omega
  have h2 : level ≠ 2 := by omega
  have h3 : level ≠ 3 := by omega
  simp [h0, h1, h2, h3]

theorem memberLimit_cases (level : Int) :
    (level ≤ 0 → memberLimit level = 10) ∧
    (level = 1 → memberLimit level = 15) ∧
    (level = 2 → memberLimit level = 20) ∧
    (level = 3 → memberLimit level = 30) ∧
    (4 ≤ level → memberLimit level = 40) := by
  refine ⟨fun h => memberLimit_of_le_zero h, ?_, ?_, ?_, fun h => memberLimit_of_four_le h⟩
  · intro h; subst h; decide
  · intro h; subst h; decide
  · intro h; subst h; decide

theorem memberLimit_monotone {a b : Int} (h : a ≤ b) : memberLimit a ≤ memberLimit b := by
  unfold memberLimit
  repeat (first | split | omega)

theorem underMemberLimit_iff (level : Int) (members : Nat) :
    underMemberLimit level members = true ↔ members < memberLimit level := by
  unfold underMemberLimit; simp

theorem underMemberLimit_ten : underMemberLimit 0 9 = true := by decide
theorem underMemberLimit_full : underMemberLimit 0 10 = false := by decide

theorem nameCheck_ok_iff (units : List Nat) :
    nameCheck units = .ok ↔ nameValid units = true := by
  unfold nameCheck nameValid nameLengthValid
  by_cases h1 : units.length < 2
  · have h2 : ¬ (2 ≤ units.length) := by omega
    simp [h1, h2]
  · by_cases h2 : 16 < units.length
    · have h3 : ¬ (units.length ≤ 16) := by omega
      simp [h1, h2, h3]
    · have h3 : 2 ≤ units.length := by omega
      have h4 : units.length ≤ 16 := by omega
      simp [h1, h2, h3, h4]

theorem nameCheck_too_short : nameCheck [65] = .nameTooShort := by decide
theorem nameCheck_too_long :
    nameCheck [65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79, 80, 81] =
      .nameTooLong := by decide
theorem nameCheck_invalid : nameCheck [65, 95] = .nameInvalid := by decide

theorem createCheck_ok_iff (units : List Nat) (level clanId : Int) (ce je now : Int)
    (unique : Bool) :
    createCheck units level clanId ce je now unique = .ok ↔
      createAllowed units level clanId ce je now unique = true := by
  unfold createCheck createAllowed
  by_cases hn : nameCheck (normalizeName units) = .ok
  · have hv : nameValid (normalizeName units) = true :=
      (nameCheck_ok_iff (normalizeName units)).mp hn
    have hne : ¬ (nameCheck (normalizeName units) ≠ .ok) := fun h => h hn
    simp only [hne, if_false, hv, Bool.true_and]
    by_cases h1 : level < 10
    · have hg : decide (10 ≤ level) = false := by
        have : ¬ (10 ≤ level) := by omega
        simp [this]
      simp [h1, hg]
    · have hge : 10 ≤ level := by omega
      have hg : decide (10 ≤ level) = true := by simp [hge]
      by_cases h2 : clanId ≠ 0
      · have hc : decide (clanId = 0) = false := by
          have : ¬ (clanId = 0) := h2
          simp [this]
        simp [h1, h2, hg, hc]
      · have hc0 : clanId = 0 := by omega
        have hc : decide (clanId = 0) = true := by simp [hc0]
        by_cases h3 : now < ce
        · have hce : decide (ce ≤ now) = false := by
            have : ¬ (ce ≤ now) := by omega
            simp [this]
          simp [h1, h2, h3, hg, hc, hce]
        · have hce0 : ce ≤ now := by omega
          have hce : decide (ce ≤ now) = true := by simp [hce0]
          by_cases h4 : now < je
          · have hje : decide (je ≤ now) = false := by
              have : ¬ (je ≤ now) := by omega
              simp [this]
            simp [h1, h2, h3, h4, hg, hc, hce, hje]
          · have hje0 : je ≤ now := by omega
            have hje : decide (je ≤ now) = true := by simp [hje0]
            by_cases h5 : unique = true
            · simp [h1, h2, h3, h4, h5, hg, hc, hce, hje]
            · have hnu : unique = false := by cases unique <;> simp_all
              simp [h1, h2, h3, h4, hnu, hg, hc, hce, hje]
  · have hnv : nameValid (normalizeName units) = false := by
      cases hv : nameValid (normalizeName units) <;>
        simp_all [nameCheck_ok_iff (normalizeName units)]
    simp [hn, hnv]

theorem createAllowed_iff (units : List Nat) (level clanId : Int) (ce je now : Int)
    (unique : Bool) :
    createAllowed units level clanId ce je now unique = true ↔
      nameValid (normalizeName units) = true ∧ 10 ≤ level ∧ clanId = 0 ∧
        ce ≤ now ∧ je ≤ now ∧ unique = true := by
  unfold createAllowed
  simp [Bool.and_eq_true, decide_eq_true_eq, and_assoc]

theorem createCheck_padded_ok :
    createCheck [32, 32, 65, 108, 112, 104, 97, 48, 49, 32, 32] 10 0 0 0 1000 true = .ok ∧
    createAllowed [32, 32, 65, 108, 112, 104, 97, 48, 49, 32, 32] 10 0 0 0 1000 true = true := by
  decide
theorem createCheck_bom_ok :
    createCheck [65279, 65, 108, 112, 104, 97, 48, 49] 10 0 0 0 1000 true = .ok ∧
    createCheck [32, 32, 65, 108, 112, 104, 97, 48, 49, 32, 32] 10 0 0 0 1000
      (!namesEqualCI [65, 108, 112, 104, 97, 48, 49] [32, 32, 65, 108, 112, 104, 97, 48, 49, 32, 32]) =
      .nameExists := by
  decide

theorem createCheck_level_too_low : createCheck [65, 66] 9 0 0 0 1000 false = .levelTooLow := by decide
theorem createCheck_already_in_clan : createCheck [65, 66] 10 5 0 0 1000 false = .alreadyInClan := by decide
theorem createCheck_create_cooldown : createCheck [65, 66] 10 0 1001 0 1000 false = .createCooldown := by decide
theorem createCheck_join_cooldown : createCheck [65, 66] 10 0 0 1001 1000 false = .joinCooldown := by decide
theorem createCheck_name_exists : createCheck [65, 66] 10 0 0 0 1000 false = .nameExists := by decide
theorem createCheck_ok_case : createCheck [65, 66] 10 0 0 0 1000 true = .ok := by decide
theorem createCheck_join_expiry_boundary : createCheck [65, 66] 10 0 0 1000 1000 true = .ok := by decide
theorem createCheck_name_precedes_level : createCheck [65] 9 0 0 0 1000 false = .nameTooShort := by decide
theorem createCheck_level_precedes_cooldown :
    createCheck [65, 66] 9 0 5000 5000 1000 false = .levelTooLow := by decide
theorem createCheck_level10_boundary :
    createCheck [65, 66] 10 0 0 0 1000 true = .ok ∧
    createCheck [65, 66] 9 0 0 0 1000 true = .levelTooLow := by decide

theorem initialClanState_level : initialClanState.level = 0 := rfl
theorem initialClanState_leaderPrivileges : initialClanState.leaderPrivileges = 2047 := rfl
theorem initialClanState_expiries :
    initialClanState.joinExpiry = 0 ∧ initialClanState.createExpiry = 0 := by decide

theorem joinExpiryAfterRemoval_eq (now : Int) :
    joinExpiryAfterRemoval now = now + 432000000 := by
  unfold joinExpiryAfterRemoval joinCooldownMs
  simp

theorem joinCooldownActive_iff (expiry now : Int) :
    joinCooldownActive expiry now = true ↔ now < expiry := by
  unfold joinCooldownActive; simp

theorem joinCooldownActive_just_removed :
    joinCooldownActive (joinExpiryAfterRemoval 1000) 1000 = true := by decide
theorem joinCooldownActive_23h59m59s : joinCooldownActive 432001000 432000999 = true := by decide
theorem joinCooldownActive_exact_24h : joinCooldownActive 432001000 432001000 = false := by decide
theorem joinCooldownActive_after : joinCooldownActive 432001000 432001001 = false := by decide

theorem joinCooldownRemaining_just_removed :
    joinCooldownRemaining (joinExpiryAfterRemoval 1000) 1000 = 432000000 := by decide
theorem joinCooldownRemaining_one_ms : joinCooldownRemaining 432001000 432000999 = 1 := by decide
theorem joinCooldownRemaining_exact : joinCooldownRemaining 432001000 432001000 = 0 := by decide
theorem joinCooldownRemaining_after : joinCooldownRemaining 432001000 432001001 = 0 := by decide
theorem joinCooldownRemaining_nonneg (expiry now : Int) :
    0 ≤ joinCooldownRemaining expiry now := by
  unfold joinCooldownRemaining; exact Int.le_max_left _ _
theorem joinCooldownRemaining_positive_iff (expiry now : Int) :
    0 < joinCooldownRemaining expiry now ↔ now < expiry := by
  unfold joinCooldownRemaining
  by_cases h : 0 ≤ expiry - now
  · have h' : now ≤ expiry := by omega
    simp only [Int.max_eq_right h, Int.lt_iff_le_and_ne]
    omega
  · have h' : expiry < now := by omega
    have h2 : ¬ (now < expiry) := by omega
    simp [Int.max_eq_left (by omega : expiry - now ≤ 0), h2]

theorem joinExpiryAfterSuccess_eq : joinExpiryAfterSuccess = 0 := rfl
theorem joinExpiryAfterSuccess_inactive (now : Int) (h : 0 ≤ now) :
    joinCooldownActive joinExpiryAfterSuccess now = false := by
  unfold joinCooldownActive joinExpiryAfterSuccess; simp; omega

/-! ## Privilege gates -/

theorem setPrivilegesCheck_ok_iff (isLeader targetSelf targetMember : Bool) (raw : Option Int) :
    setPrivilegesCheck isLeader targetSelf targetMember raw = .ok ↔
      isLeader = true ∧ targetSelf = false ∧ targetMember = true ∧
      ∃ value : Int, raw = some value ∧ 0 ≤ value := by
  unfold setPrivilegesCheck
  cases isLeader
  · simp
  · cases targetSelf
    · cases targetMember
      · simp
      · cases raw with
        | none => simp
        | some value =>
          by_cases hv : value < 0
          · have h0 : ¬ (0 ≤ value) := by omega
            simp [hv, h0]
          · have h0 : 0 ≤ value := by omega
            simp [hv, h0]
    · simp

theorem setPrivilegesValue_eq (isLeader targetSelf targetMember : Bool) (value : Int)
    (h : setPrivilegesCheck isLeader targetSelf targetMember (some value) = .ok) :
    setPrivilegesValue isLeader targetSelf targetMember (some value) =
      some (value.toNat % 2048) := by
  unfold setPrivilegesValue; simp [h]

theorem setPrivilegesValue_le (isLeader targetSelf targetMember : Bool) (raw : Option Int)
    {v : Nat} (h : setPrivilegesValue isLeader targetSelf targetMember raw = some v) :
    v ≤ cpAll := by
  unfold setPrivilegesValue at h
  split at h
  · cases raw with
    | none => simp at h
    | some value =>
      simp only [Option.some.injEq] at h
      subst h
      have hlt := Nat.mod_lt value.toNat (by decide : 0 < 2048)
      unfold cpAll
      omega
  · simp at h

theorem setPrivilegesValue_known_4095 :
    setPrivilegesValue true false true (some 4095) = some 2047 := by decide
theorem setPrivilegesValue_known_1 :
    setPrivilegesValue true false true (some 1) = some 1 := by decide
theorem setPrivilegesValue_none_nonleader :
    setPrivilegesValue false false true (some 1) = none := by decide

theorem setPrivileges_nonleader :
    setPrivilegesCheck false false true (some 1) = .notAuthorized := by decide
theorem setPrivileges_self :
    setPrivilegesCheck true true true (some 1) = .cannotChangeSelf := by decide
theorem setPrivileges_nonmember :
    setPrivilegesCheck true false false (some 1) = .notMember := by decide
theorem setPrivileges_negative :
    setPrivilegesCheck true false true (some (-1)) = .invalidPrivileges := by decide
theorem setPrivileges_noninteger :
    setPrivilegesCheck true false true none = .invalidPrivileges := by decide

theorem pledgePowerActionOf_one : pledgePowerActionOf 1 = some .showSelf := by decide
theorem pledgePowerActionOf_two : pledgePowerActionOf 2 = some .showTarget := by decide
theorem pledgePowerActionOf_three : pledgePowerActionOf 3 = some .setPrivileges := by decide
theorem pledgePowerActionOf_four : pledgePowerActionOf 4 = none := by decide

theorem pledgePowerAllowed_show_self (inClan isLeader sameClan : Bool) :
    pledgePowerAllowed inClan 1 isLeader sameClan = inClan := by
  cases inClan <;> simp [pledgePowerAllowed, pledgePowerActionOf]
theorem pledgePowerAllowed_show_target (isLeader sameClan : Bool) :
    pledgePowerAllowed true 2 isLeader sameClan = (isLeader && sameClan) := by
  unfold pledgePowerAllowed; simp [pledgePowerActionOf]
theorem pledgePowerAllowed_set_nonleader :
    pledgePowerAllowed true 3 false true = false := by decide
theorem pledgePowerAllowed_set_nonmember :
    pledgePowerAllowed true 3 true false = false := by decide
theorem pledgePowerAllowed_set_ok : pledgePowerAllowed true 3 true true = true := by decide
theorem pledgePowerAllowed_invalid_action :
    pledgePowerAllowed true 4 true true = false := by decide
theorem pledgePowerAllowed_no_clan : pledgePowerAllowed false 1 true true = false := by decide
theorem pledgePowerActionOf_cases (action : Nat) :
    (pledgePowerActionOf action = some .showSelf ↔ action = 1) ∧
      (pledgePowerActionOf action = some .showTarget ↔ action = 2) ∧
      (pledgePowerActionOf action = some .setPrivileges ↔ action = 3) ∧
      (pledgePowerActionOf action = none ↔ action ≠ 1 ∧ action ≠ 2 ∧ action ≠ 3) := by
  unfold pledgePowerActionOf
  by_cases h1 : action = 1 <;> by_cases h2 : action = 2 <;> by_cases h3 : action = 3 <;>
    simp [h1, h2, h3]
theorem pledgePowerAllowed_iff (inClan : Bool) (action : Nat) (isLeader sameClan : Bool) :
    pledgePowerAllowed inClan action isLeader sameClan = true ↔
      inClan = true ∧
        (action = 1 ∨ ((action = 2 ∨ action = 3) ∧ isLeader = true ∧ sameClan = true)) := by
  unfold pledgePowerAllowed pledgePowerActionOf
  by_cases h1 : action = 1
  · subst h1; cases inClan <;> cases isLeader <;> cases sameClan <;> simp
  · by_cases h2 : action = 2
    · subst h2; cases inClan <;> cases isLeader <;> cases sameClan <;> simp
    · by_cases h3 : action = 3
      · subst h3; cases inClan <;> cases isLeader <;> cases sameClan <;> simp
      · cases inClan <;> cases isLeader <;> cases sameClan <;> simp [h1, h2, h3]

/-! ## Invitation, acceptance and exit rules -/

theorem inviteCheck_ok_iff (inClan : Bool) (privileges : Nat) (targetExists targetSelf : Bool)
    (penalty : Int) (targetClanId : Int) (targetJoinExpiry : Int)
    (memberCount : Nat) (clanLevel : Int) (now : Int) :
    inviteCheck inClan privileges targetExists targetSelf penalty targetClanId targetJoinExpiry
      memberCount clanLevel now = .ok ↔
    inviteAllowed inClan privileges targetExists targetSelf penalty targetClanId targetJoinExpiry
      memberCount clanLevel now = true := by
  unfold inviteCheck inviteAllowed
  cases inClan
  · simp
  · cases hb : bitSet privileges cpJoinClan
    · simp
    · cases targetExists
      · simp
      · cases targetSelf
        · by_cases h5 : now < penalty
          · have hp : ¬ (penalty ≤ now) := by omega
            simp [h5, hp]
          · have hp : penalty ≤ now := by omega
            by_cases h6 : targetClanId = 0
            · have h6d : decide (targetClanId = 0) = true := by simp [h6]
              by_cases h7 : now < targetJoinExpiry
              · have hj : decide (targetJoinExpiry ≤ now) = false := by
                  have : ¬ (targetJoinExpiry ≤ now) := by omega
                  simp [this]
                simp [h5, hp, h6, h6d, h7, hj]
              · have hj0 : targetJoinExpiry ≤ now := by omega
                have hj : decide (targetJoinExpiry ≤ now) = true := by simp [hj0]
                by_cases h8 : memberLimit clanLevel ≤ memberCount
                · have hlt : ¬ (memberCount < memberLimit clanLevel) := by omega
                  simp [h5, hp, h6, h6d, h7, hj, h8, hlt]
                · have hlt : memberCount < memberLimit clanLevel := by omega
                  simp [h5, hp, h6, h6d, h7, hj, h8, hlt]
            · have h6d : decide (targetClanId = 0) = false := by simp [h6]
              simp [h5, hp, h6, h6d]
        · simp

theorem inviteCheck_no_clan :
    inviteCheck false 1 true false 0 0 0 0 0 100 = .noClan := by decide
theorem inviteCheck_no_privilege :
    inviteCheck true 0 true false 0 0 0 0 0 100 = .noPrivilege := by decide
theorem inviteCheck_self_target :
    inviteCheck true 1 true true 0 0 0 0 0 100 = .invalidTarget := by decide
theorem inviteCheck_offline_target :
    inviteCheck true 1 false false 0 0 0 0 0 100 = .invalidTarget := by decide
theorem inviteCheck_target_has_clan :
    inviteCheck true 1 true false 0 7 0 0 0 100 = .targetHasClan := by decide
theorem inviteCheck_clan_invite_penalty :
    inviteCheck true 1 true false 200 0 0 0 0 100 = .clanInviteCooldown := by decide
theorem inviteCheck_target_cooldown_before_capacity :
    inviteCheck true 1 true false 0 0 101 10 0 100 = .targetJoinCooldown := by decide
theorem inviteCheck_penalty_before_capacity :
    inviteCheck true 1 true false 200 0 0 10 0 100 = .clanInviteCooldown := by decide
theorem inviteCheck_target_has_clan_before_cooldown :
    inviteCheck true 1 true false 0 7 101 10 0 100 = .targetHasClan := by decide
theorem inviteCheck_clan_full_known :
    inviteCheck true 1 true false 0 0 0 10 0 100 = .clanFull ∧
    inviteCheck true 1 true false 0 0 0 15 1 100 = .clanFull ∧
    inviteCheck true 1 true false 0 0 0 20 2 100 = .clanFull ∧
    inviteCheck true 1 true false 0 0 0 30 3 100 = .clanFull ∧
    inviteCheck true 1 true false 0 0 0 40 4 100 = .clanFull := by decide
theorem inviteCheck_under_limit_l4 :
    inviteCheck true 1 true false 0 0 0 39 4 100 = .ok := by decide
theorem inviteCheck_capacity_boundary_level2 :
    inviteCheck true 1 true false 0 0 0 20 2 100 = .clanFull ∧
    inviteCheck true 1 true false 0 0 0 19 2 100 = .ok := by decide
theorem inviteCheck_ok_known :
    inviteCheck true 1 true false 0 0 0 9 0 100 = .ok := by decide
theorem inviteCheck_not_full_members_precede_capacity :
    inviteCheck true 1 true false 0 0 0 10 1 100 = .ok := by decide

theorem acceptCheck_ok_iff (inviteValid : Bool) (answer : Nat) (inviterInClan : Bool)
    (inviterPrivileges : Nat) (targetClanless targetSelf : Bool)
    (penalty : Int) (targetJoinExpiry : Int) (memberCount : Nat) (clanLevel : Int)
    (now : Int) :
    acceptCheck inviteValid answer inviterInClan inviterPrivileges targetClanless targetSelf
      penalty targetJoinExpiry memberCount clanLevel now = .ok ↔
    acceptAllowed inviteValid answer inviterInClan inviterPrivileges targetClanless targetSelf
      penalty targetJoinExpiry memberCount clanLevel now = true := by
  unfold acceptCheck acceptAllowed
  cases inviteValid
  · simp
  · by_cases ha : answer = 0
    · simp [ha]
    · have han : answer ≠ 0 := ha
      cases inviterInClan
      · simp [han]
      · cases hb : bitSet inviterPrivileges cpJoinClan
        · simp [han]
        · cases targetSelf
          · by_cases h5 : now < penalty
            · have hp : ¬ (penalty ≤ now) := by omega
              simp [han, h5, hp]
            · have hp : penalty ≤ now := by omega
              cases targetClanless
              · simp [han, h5, hp]
              · by_cases h7 : now < targetJoinExpiry
                · have hj : decide (targetJoinExpiry ≤ now) = false := by
                    have : ¬ (targetJoinExpiry ≤ now) := by omega
                    simp [this]
                  simp [han, h5, hp, h7, hj]
                · have hj0 : targetJoinExpiry ≤ now := by omega
                  have hj : decide (targetJoinExpiry ≤ now) = true := by simp [hj0]
                  by_cases h8 : memberLimit clanLevel ≤ memberCount
                  · have hlt : ¬ (memberCount < memberLimit clanLevel) := by omega
                    simp [han, h5, hp, h7, hj, h8, hlt]
                  · have hlt : memberCount < memberLimit clanLevel := by omega
                    simp [han, h5, hp, h7, hj, h8, hlt]
          · simp [han]

theorem acceptCheck_ok_known :
    acceptCheck true 1 true 1 true false 0 0 5 0 100 = .ok := by decide
theorem acceptCheck_declined :
    acceptCheck true 0 true 1 true false 0 0 5 0 100 = .declined := by decide
theorem acceptCheck_missing_invite :
    acceptCheck false 1 true 1 true false 0 0 5 0 100 = .missingInvite := by decide
theorem acceptCheck_target_joined :
    acceptCheck true 1 true 1 false false 0 0 5 0 100 = .targetHasClan := by decide
theorem acceptCheck_inviter_left :
    acceptCheck true 1 false 1 true false 0 0 5 0 100 = .noClan := by decide
theorem acceptCheck_no_privilege :
    acceptCheck true 1 true 0 true false 0 0 5 0 100 = .noPrivilege := by decide
theorem acceptCheck_clan_full :
    acceptCheck true 1 true 1 true false 0 0 10 0 100 = .clanFull := by decide
theorem acceptCheck_target_cooldown :
    acceptCheck true 1 true 1 true false 0 101 5 0 100 = .targetJoinCooldown := by decide
theorem acceptCheck_decline_consumes_invite :
    acceptCheck true 0 false 0 true false 0 0 10 0 100 = .declined := by decide

theorem leaveCheck_ok : leaveCheck true false = .ok := by decide
theorem leaveCheck_leader : leaveCheck true true = .leaderCannotLeave := by decide
theorem leaveCheck_no_clan : leaveCheck false false = .noClan := by decide
theorem oustCheck_leader_ok : oustCheck true true true false = .ok := by decide
theorem oustCheck_non_leader : oustCheck true false true false = .notAuthorized := by decide
theorem oustCheck_self : oustCheck true true true true = .leaderCannotLeave := by decide
theorem oustCheck_missing : oustCheck true true false false = .notMember := by decide
theorem oustCheck_no_clan : oustCheck false true true false = .notAuthorized := by decide

theorem leaveCheck_code_iff (inClan isLeader : Bool) (c : ExitCode) :
    leaveCheck inClan isLeader = c ↔
      (c = .noClan ∧ inClan = false) ∨
      (c = .leaderCannotLeave ∧ inClan = true ∧ isLeader = true) ∨
      (c = .ok ∧ inClan = true ∧ isLeader = false) := by
  unfold leaveCheck
  cases inClan <;> cases isLeader <;> cases c <;> simp
theorem oustCheck_code_iff (inClan isLeader targetFound targetSelf : Bool) (c : ExitCode) :
    oustCheck inClan isLeader targetFound targetSelf = c ↔
      (c = .notAuthorized ∧ (inClan = false ∨ isLeader = false)) ∨
      (c = .notMember ∧ inClan = true ∧ isLeader = true ∧ targetFound = false) ∨
      (c = .leaderCannotLeave ∧ inClan = true ∧ isLeader = true ∧ targetFound = true ∧
        targetSelf = true) ∨
      (c = .ok ∧ inClan = true ∧ isLeader = true ∧ targetFound = true ∧ targetSelf = false) := by
  unfold oustCheck
  cases inClan <;> cases isLeader <;> cases targetFound <;> cases targetSelf <;> cases c <;> simp
theorem dissolveCheck_code_iff (inClan isLeader hallOwnedOrBid alreadyDissolving : Bool)
    (c : DissolveCode) :
    dissolveCheck inClan isLeader hallOwnedOrBid alreadyDissolving = c ↔
      (c = .noClan ∧ inClan = false) ∨
      (c = .notLeader ∧ inClan = true ∧ isLeader = false) ∨
      (c = .hallOwnedOrBid ∧ inClan = true ∧ isLeader = true ∧ hallOwnedOrBid = true) ∨
      (c = .alreadyDissolving ∧ inClan = true ∧ isLeader = true ∧ hallOwnedOrBid = false ∧
        alreadyDissolving = true) ∨
      (c = .ok ∧ inClan = true ∧ isLeader = true ∧ hallOwnedOrBid = false ∧
        alreadyDissolving = false) := by
  unfold dissolveCheck
  cases inClan <;> cases isLeader <;> cases hallOwnedOrBid <;> cases alreadyDissolving <;>
    cases c <;> simp

theorem removedMember_fields (now : Int) (m : MemberRecord) :
    (removedMember now m).clanId = 0 ∧ (removedMember now m).privileges = 0 ∧
    (removedMember now m).title = [] ∧
    (removedMember now m).joinExpiry = now + 432000000 := by
  unfold removedMember joinExpiryAfterRemoval joinCooldownMs
  simp

theorem removedMember_preserves_createExpiry (now : Int) (m : MemberRecord) :
    (removedMember now m).createExpiry = m.createExpiry := rfl

theorem applyExit_ok (now : Int) (m : MemberRecord) :
    applyExit .ok now m = some (removedMember now m) := rfl
theorem applyExit_reject (code : ExitCode) (h : code ≠ .ok) (now : Int) (m : MemberRecord) :
    applyExit code now m = none := by
  unfold applyExit; simp [h]
theorem applyExit_leader_leave_none (now : Int) (m : MemberRecord) :
    applyExit (leaveCheck true true) now m = none := by
  simp [applyExit, leaveCheck]
theorem applyExit_leave_ok (now : Int) (m : MemberRecord) :
    applyExit (leaveCheck true false) now m = some (removedMember now m) := by
  simp [applyExit, leaveCheck]
theorem applyExit_oust_ok (now : Int) (m : MemberRecord) :
    applyExit (oustCheck true true true false) now m = some (removedMember now m) := by
  simp [applyExit, oustCheck]

/-! ## Dissolve and clan-hall block -/

theorem dissolveCheck_known :
    dissolveCheck true true false false = .ok ∧
    dissolveCheck false true false false = .noClan ∧
    dissolveCheck true false false false = .notLeader ∧
    dissolveCheck true true true false = .hallOwnedOrBid ∧
    dissolveCheck true true false true = .alreadyDissolving ∧
    dissolveExpiries 1000 = (604801000, 864001000) := by decide

theorem dissolvedMember_fields (m : MemberRecord) :
    (dissolvedMember m).clanId = 0 ∧ (dissolvedMember m).privileges = 0 ∧
    (dissolvedMember m).title = [] ∧ (dissolvedMember m).joinExpiry = 0 ∧
    (dissolvedMember m).createExpiry = m.createExpiry := by
  unfold dissolvedMember; simp

theorem dissolveWorld_clan_removed (w : ClanWorld) :
    (dissolveWorld .ok w).clanExists = false := rfl
theorem dissolveWorld_name_reusable (w : ClanWorld) :
    (dissolveWorld .ok w).nameTaken = false := rfl
theorem dissolveWorld_member_count (w : ClanWorld) :
    (dissolveWorld .ok w).members.length = w.members.length := by
  simp [dissolveWorld]
theorem dissolveWorld_members_cleared (w : ClanWorld) :
    ∀ m ∈ (dissolveWorld .ok w).members,
      m.clanId = 0 ∧ m.privileges = 0 ∧ m.title = [] ∧ m.joinExpiry = 0 := by
  intro m hm
  simp only [dissolveWorld, if_true, List.mem_map] at hm
  rcases hm with ⟨origin, _, rfl⟩
  have h := dissolvedMember_fields origin
  exact ⟨h.1, h.2.1, h.2.2.1, h.2.2.2.1⟩
theorem dissolveWorld_rejected (code : DissolveCode) (h : code ≠ .ok) (w : ClanWorld) :
    dissolveWorld code w = w := by
  unfold dissolveWorld; simp [h]
theorem dissolveWorld_hall_block_unchanged (w : ClanWorld) (already : Bool)
    (h : w.hallOwnedOrBid = true) :
    dissolveWorld (dissolveCheck w.clanExists true w.hallOwnedOrBid already) w = w := by
  cases w.clanExists <;> cases already <;> simp [dissolveCheck, dissolveWorld, h]

/-! ## Clan level-up costs and atomic spending -/

theorem levelUpAllowed_implies_sp {isLeader dissolving : Bool} {st : LevelUpState}
    (h : levelUpAllowed isLeader dissolving st = true) : levelSp st.level ≤ st.sp := by
  unfold levelUpAllowed at h
  simp only [Bool.and_eq_true, decide_eq_true_eq] at h
  rcases h with ⟨⟨⟨⟨⟨_, _⟩, _⟩, hsp⟩, _⟩, _⟩
  exact hsp

theorem levelUpAllowed_implies_adena {isLeader dissolving : Bool} {st : LevelUpState}
    (h : levelUpAllowed isLeader dissolving st = true) : levelAdena st.level ≤ st.adena := by
  unfold levelUpAllowed at h
  simp only [Bool.and_eq_true, decide_eq_true_eq] at h
  rcases h with ⟨⟨⟨⟨⟨_, _⟩, _⟩, _⟩, had⟩, _⟩
  exact had

theorem levelUpAllowed_implies_proof {isLeader dissolving : Bool} {st : LevelUpState}
    (h : levelUpAllowed isLeader dissolving st = true) :
    match levelProofItem st.level with
    | none => True
    | some item => st.heldProof = some item := by
  unfold levelUpAllowed at h
  simp only [Bool.and_eq_true, decide_eq_true_eq] at h
  rcases h with ⟨_, hproof⟩
  cases hitem : levelProofItem st.level with
  | none => trivial
  | some item =>
    rw [hitem] at hproof
    simpa using hproof

theorem levelUpCheck_ok_iff (isLeader dissolving : Bool) (st : LevelUpState) :
    levelUpCheck isLeader dissolving st = .ok ↔
      levelUpAllowed isLeader dissolving st = true := by
  unfold levelUpCheck levelUpAllowed
  cases isLeader
  · simp
  · cases dissolving
    · by_cases hcap : 5 ≤ st.level
      · have hlt : ¬ (st.level < 5) := by omega
        simp [hcap, hlt]
      · have hlt : st.level < 5 := by omega
        have hlt' : decide (st.level < 5) = true := by simp [hlt]
        by_cases hsp : st.sp < levelSp st.level
        · have hsp' : decide (levelSp st.level ≤ st.sp) = false := by
            have : ¬ (levelSp st.level ≤ st.sp) := by omega
            simp [this]
          simp [hcap, hlt, hlt', hsp, hsp']
        · have hsp0 : levelSp st.level ≤ st.sp := by omega
          have hsp' : decide (levelSp st.level ≤ st.sp) = true := by simp [hsp0]
          by_cases had : st.adena < levelAdena st.level
          · have had' : decide (levelAdena st.level ≤ st.adena) = false := by
              have : ¬ (levelAdena st.level ≤ st.adena) := by omega
              simp [this]
            simp [hcap, hlt, hlt', hsp, hsp', had, had']
          · have had0 : levelAdena st.level ≤ st.adena := by omega
            have had' : decide (levelAdena st.level ≤ st.adena) = true := by simp [had0]
            cases hp : levelProofItem st.level with
            | none => simp [hcap, hlt, hlt', hsp, hsp', had, had', hp]
            | some item =>
              by_cases hh : st.heldProof = some item
              · simp [hcap, hlt, hlt', hsp, hsp', had, had', hp, hh]
              · simp [hcap, hlt, hlt', hsp, hsp', had, had', hp, hh]
    · simp

theorem levelUp_some_iff (isLeader dissolving : Bool) (st : LevelUpState) :
    (levelUp isLeader dissolving st).isSome ↔
      levelUpAllowed isLeader dissolving st = true := by
  unfold levelUp
  split <;> simp_all

theorem levelUp_none_of_not_allowed {isLeader dissolving : Bool} {st : LevelUpState}
    (h : levelUpAllowed isLeader dissolving st = false) :
    levelUp isLeader dissolving st = none := by
  unfold levelUp; simp [h]

theorem levelUp_level_succ {isLeader dissolving : Bool} {st st' : LevelUpState}
    (h : levelUp isLeader dissolving st = some st') : st'.level = st.level + 1 := by
  unfold levelUp at h
  split at h
  · simp only [Option.some.injEq] at h
    subst h
    rfl
  · simp at h

theorem levelUp_sp_conservation {isLeader dissolving : Bool} {st st' : LevelUpState}
    (h : levelUp isLeader dissolving st = some st') :
    st'.sp + levelSp st.level = st.sp := by
  unfold levelUp at h
  split at h
  · rename_i hall
    simp only [Option.some.injEq] at h
    have hsp := levelUpAllowed_implies_sp hall
    rw [← h]
    show st.sp - levelSp st.level + levelSp st.level = st.sp
    omega
  · simp at h

theorem levelUp_adena_conservation {isLeader dissolving : Bool} {st st' : LevelUpState}
    (h : levelUp isLeader dissolving st = some st') :
    st'.adena + levelAdena st.level = st.adena := by
  unfold levelUp at h
  split at h
  · rename_i hall
    simp only [Option.some.injEq] at h
    have had := levelUpAllowed_implies_adena hall
    rw [← h]
    show st.adena - levelAdena st.level + levelAdena st.level = st.adena
    omega
  · simp at h

theorem levelUp_consumes_proof {isLeader dissolving : Bool} {st st' : LevelUpState}
    {item : Nat} (hitem : levelProofItem st.level = some item)
    (h : levelUp isLeader dissolving st = some st') :
    st.heldProof = some item ∧ st'.heldProof = none := by
  unfold levelUp at h
  split at h
  · rename_i hall
    simp only [Option.some.injEq] at h
    subst h
    have hproof := levelUpAllowed_implies_proof hall
    rw [hitem] at hproof
    exact ⟨hproof, by simp [hitem]⟩
  · simp at h

theorem levelUp_cap_none {isLeader dissolving : Bool} {st : LevelUpState}
    (h : 5 ≤ st.level) : levelUp isLeader dissolving st = none := by
  have hnot : levelUpAllowed isLeader dissolving st = false := by
    unfold levelUpAllowed
    have hlt : ¬ (st.level < 5) := by omega
    simp [hlt]
  exact levelUp_none_of_not_allowed hnot

theorem levelUp_0_to_1 :
    levelUp true false { level := 0, sp := 30000, adena := 650000, heldProof := none } =
      some { level := 1, sp := 0, adena := 0, heldProof := none } := by decide
theorem levelUp_1_to_2 :
    levelUp true false { level := 1, sp := 150000, adena := 2500000, heldProof := none } =
      some { level := 2, sp := 0, adena := 0, heldProof := none } := by decide
theorem levelUp_2_to_3 :
    levelUp true false { level := 2, sp := 500000, adena := 0, heldProof := some 1419 } =
      some { level := 3, sp := 0, adena := 0, heldProof := none } := by decide
theorem levelUp_3_to_4 :
    levelUp true false { level := 3, sp := 1400000, adena := 0, heldProof := some 3874 } =
      some { level := 4, sp := 0, adena := 0, heldProof := none } := by decide
theorem levelUp_4_to_5 :
    levelUp true false { level := 4, sp := 3500000, adena := 0, heldProof := some 3870 } =
      some { level := 5, sp := 0, adena := 0, heldProof := none } := by decide

theorem levelUp_level5_cap :
    levelUp true false { level := 5, sp := 9999999, adena := 9999999, heldProof := some 3870 } =
      none := by decide
theorem levelUp_not_leader :
    levelUp false false { level := 0, sp := 30000, adena := 650000, heldProof := none } = none := by decide
theorem levelUp_dissolving :
    levelUp true true { level := 0, sp := 30000, adena := 650000, heldProof := none } = none := by decide
theorem levelUp_sp_short :
    levelUp true false { level := 0, sp := 29999, adena := 650000, heldProof := none } = none := by decide
theorem levelUp_adena_short :
    levelUp true false { level := 0, sp := 30000, adena := 649999, heldProof := none } = none := by decide
theorem levelUp_proof_missing :
    levelUp true false { level := 2, sp := 500000, adena := 0, heldProof := none } = none := by decide
theorem levelUp_proof_wrong :
    levelUp true false { level := 2, sp := 500000, adena := 0, heldProof := some 3874 } = none := by decide

theorem levelUp_check_codes_known :
    levelUpCheck true false { level := 5, sp := 9999999, adena := 9999999, heldProof := some 3870 } = .maxLevel ∧
    levelUpCheck false false { level := 0, sp := 30000, adena := 650000, heldProof := none } = .notLeader ∧
    levelUpCheck true true { level := 0, sp := 30000, adena := 650000, heldProof := none } = .clanDissolving ∧
    levelUpCheck true false { level := 0, sp := 29999, adena := 650000, heldProof := none } = .insufficientSp ∧
    levelUpCheck true false { level := 0, sp := 30000, adena := 649999, heldProof := none } = .insufficientAdena ∧
    levelUpCheck true false { level := 2, sp := 500000, adena := 0, heldProof := some 3874 } = .missingProofItem := by decide

theorem levelUp_duplicate_second_fails :
    levelUp true false { level := 0, sp := 30000, adena := 650000, heldProof := none } =
      some { level := 1, sp := 0, adena := 0, heldProof := none } ∧
    levelUp true false { level := 1, sp := 0, adena := 0, heldProof := none } = none ∧
    levelUpCheck true false { level := 1, sp := 0, adena := 0, heldProof := none } = .insufficientSp := by decide

/-! ## Title and crest constraints -/

theorem titleCheck_ok_iff (inClan : Bool) (privileges : Nat) (clanLevel : Nat)
    (targetInClan : Bool) (titleUnits : List Nat) :
    titleCheck inClan privileges clanLevel targetInClan titleUnits = .ok ↔
    titleAllowed inClan privileges clanLevel targetInClan titleUnits = true := by
  unfold titleCheck titleAllowed
  cases inClan
  · simp
  · cases hb : bitSet privileges cpGiveTitle
    · simp
    · by_cases hl : clanLevel < 3
      · have hge : decide (3 ≤ clanLevel) = false := by
          have : ¬ (3 ≤ clanLevel) := by omega
          simp [this]
        simp [hb, hl, hge]
      · have hge0 : 3 ≤ clanLevel := by omega
        have hge : decide (3 ≤ clanLevel) = true := by simp [hge0]
        cases targetInClan
        · simp [hb, hl, hge]
        · by_cases hlen : 32 < titleUnits.length
          · have hdl : decide (titleUnits.length ≤ 32) = false := by
              have : ¬ (titleUnits.length ≤ 32) := by omega
              simp [this]
            simp [hb, hl, hge, hlen, hdl]
          · have hdl0 : titleUnits.length ≤ 32 := by omega
            have hdl : decide (titleUnits.length ≤ 32) = true := by simp [hdl0]
            simp [hb, hl, hge, hlen, hdl]

theorem titleCheck_ok_known :
    titleCheck true 2 3 true [75, 110, 105, 103, 104, 116] = .ok := by decide
theorem titleCheck_no_privilege : titleCheck true 0 3 true [65] = .noPrivilege := by decide
theorem titleCheck_level_two : titleCheck true 2 2 true [65] = .levelTooLow := by decide
theorem titleCheck_not_member : titleCheck true 2 3 false [65] = .notMember := by decide
theorem titleCheck_no_clan : titleCheck false 2 3 true [65] = .noClan := by decide
theorem titleCheck_length_boundary :
    titleCheck true 2 3 true (List.replicate 32 120) = .ok ∧
    titleCheck true 2 3 true (List.replicate 33 120) = .titleTooLong := by decide
theorem titleCheck_order_privilege_before_level :
    titleCheck true 0 1 true (List.replicate 33 120) = .noPrivilege := by decide

theorem crestCheck_ok_iff (inClan : Bool) (privileges : Nat) (dissolving : Bool)
    (clanLevel byteLen : Nat) :
    crestCheck inClan privileges dissolving clanLevel byteLen = .ok ↔
    crestAllowed inClan privileges dissolving clanLevel byteLen = true := by
  unfold crestCheck crestAllowed
  cases inClan
  · simp
  · cases hb : bitSet privileges cpManageCrest
    · simp
    · cases dissolving
      · by_cases hz : byteLen = 0
        · simp [hb, hz]
        · have hnz : byteLen ≠ 0 := hz
          by_cases hbig : 3072 < byteLen
          · have hdl : decide (byteLen ≤ 3072) = false := by
              have : ¬ (byteLen ≤ 3072) := by omega
              simp [this]
            simp [hb, hz, hnz, hbig, hdl]
          · have hdl0 : byteLen ≤ 3072 := by omega
            have hdl : decide (byteLen ≤ 3072) = true := by simp [hdl0]
            by_cases hl : clanLevel < 3
            · have hge : decide (3 ≤ clanLevel) = false := by
                have : ¬ (3 ≤ clanLevel) := by omega
                simp [this]
              simp [hb, hz, hnz, hbig, hdl, hl, hge]
            · have hge0 : 3 ≤ clanLevel := by omega
              have hge : decide (3 ≤ clanLevel) = true := by simp [hge0]
              simp [hb, hz, hnz, hbig, hdl, hl, hge]
      · simp

theorem crestCheck_deleted_iff (inClan : Bool) (privileges : Nat) (dissolving : Bool)
    (clanLevel byteLen : Nat) :
    crestCheck inClan privileges dissolving clanLevel byteLen = .deleted ↔
    crestClearAllowed inClan privileges dissolving byteLen = true := by
  unfold crestCheck crestClearAllowed
  cases inClan
  · simp
  · cases hb : bitSet privileges cpManageCrest
    · simp
    · cases dissolving
      · by_cases hz : byteLen = 0
        · simp [hb, hz]
        · by_cases hbig : 3072 < byteLen <;> by_cases hl : clanLevel < 3 <;>
            simp [hb, hz, hbig, hl]
      · simp

theorem crestCheck_known :
    crestCheck true 8 false 3 256 = .ok ∧
    crestCheck true 8 false 3 3072 = .ok ∧
    crestCheck true 8 false 0 0 = .deleted ∧
    crestCheck true 8 false 2 100 = .levelTooLow ∧
    crestCheck true 8 false 3 3073 = .crestTooLarge ∧
    crestCheck true 8 true 3 100 = .clanDissolving ∧
    crestCheck true 0 false 3 100 = .noPrivilege ∧
    crestCheck false 8 false 3 100 = .noClan := by decide

theorem removedMember_title (now : Int) (m : MemberRecord) :
    (removedMember now m).title = [] := rfl
theorem dissolve_clears_title (m : MemberRecord) : (dissolvedMember m).title = [] := rfl

theorem crestIdMin_eq : crestIdMin = 268435456 := rfl
theorem crestIdMax_eq : crestIdMax = 2147483647 := rfl
theorem crestIdInHighRange_known :
    crestIdInHighRange 268435456 = true ∧ crestIdInHighRange 2147483647 = true ∧
    crestIdInHighRange 268435455 = false ∧ crestIdInHighRange 2147483648 = false := by decide
theorem crestIdInHighRange_bounds (id : Nat) (h : crestIdInHighRange id = true) :
    crestIdMin ≤ id ∧ id ≤ crestIdMax := by
  unfold crestIdInHighRange at h
  have h' : crestIdMin ≤ id ∧ id ≤ crestIdMax := by
    simpa using h
  exact h'

theorem isLegacyBmpPayload_true :
    isLegacyBmpPayload (0x42 :: 0x4d :: List.replicate 52 0) = true := by decide
theorem isLegacyBmpPayload_short :
    isLegacyBmpPayload (0x42 :: 0x4d :: List.replicate 51 0) = false := by decide
theorem isLegacyBmpPayload_not_bm :
    isLegacyBmpPayload (0x00 :: 0x4d :: List.replicate 52 0) = false := by decide
theorem isLegacyBmpPayload_implies_length (bytes : List Nat)
    (h : isLegacyBmpPayload bytes = true) : 54 ≤ bytes.length := by
  unfold isLegacyBmpPayload at h
  simp only [Bool.and_eq_true, decide_eq_true_eq] at h
  exact h.1
theorem crestClientData_passthrough (encode : List Nat → List Nat) (bytes : List Nat)
    (h : isLegacyBmpPayload bytes = false) : crestClientData encode bytes = bytes := by
  unfold crestClientData; simp [h]
theorem crestClientData_transcodes (encode : List Nat → List Nat) (bytes : List Nat)
    (h : isLegacyBmpPayload bytes = true) : crestClientData encode bytes = encode bytes := by
  unfold crestClientData; simp [h]

/-! ## Clan-war declaration order -/

theorem warRefusalCheck_known :
    warRefusalCheck { id := 1, level := 3, members := 15, allyId := 0, dissolving := false } true = none ∧
    warRefusalCheck { id := 1, level := 3, members := 14, allyId := 0, dissolving := false } true = some .clanMembers ∧
    warRefusalCheck { id := 1, level := 3, members := 14, allyId := 0, dissolving := false } false = none ∧
    warRefusalCheck { id := 1, level := 2, members := 15, allyId := 0, dissolving := false } false = some .clanLevel ∧
    warRefusalCheck { id := 1, level := 3, members := 15, allyId := 0, dissolving := true } false = some .clanDissolving := by decide

theorem warRefusalCheck_some_ne_ok {clan : WarClanRef} {requireMembers : Bool} {code : WarCode}
    (h : warRefusalCheck clan requireMembers = some code) : code ≠ .ok := by
  unfold warRefusalCheck at h
  split at h
  · simp only [Option.some.injEq] at h; subst h; decide
  · split at h
    · simp only [Option.some.injEq] at h; subst h; decide
    · split at h
      · simp only [Option.some.injEq] at h; subst h; decide
      · simp at h

theorem warDeclarationCheck_ok_iff (clan target : Option WarClanRef) (outgoingCount : Nat)
    (memberCountEnabled replying : Bool) :
    warDeclarationCheck clan target outgoingCount memberCountEnabled replying = .ok ↔
    warDeclarationAllowedState clan target outgoingCount memberCountEnabled replying = true := by
  unfold warDeclarationCheck warDeclarationAllowedState
  cases clan with
  | none => simp
  | some c =>
    cases target with
    | none => simp
    | some t =>
      by_cases hid : c.id = t.id
      · simp [hid]
      · have hne : c.id ≠ t.id := hid
        cases hally : sameAlliance c.allyId t.allyId
        · cases hrc : warRefusalCheck c memberCountEnabled with
          | some code => simp [hid, hally, hrc, warRefusalCheck_some_ne_ok hrc]
          | none =>
            cases hrt : warRefusalCheck t (memberCountEnabled && !replying) with
            | some code => simp [hid, hally, hrc, hrt, hne, warRefusalCheck_some_ne_ok hrt]
            | none =>
              by_cases hlim : outgoingCount < warMaxDeclarations
              · simp [hid, hally, hrc, hrt, hlim, hne]
              · have hlim' : ¬ (outgoingCount < warMaxDeclarations) := hlim
                simp [hid, hally, hrc, hrt, hlim, hlim', hne]
        · simp [hid, hally, hne]

theorem warDeclarationCheck_not_found :
    warDeclarationCheck none none 0 true false = .clanNotFound := by decide
theorem warDeclarationCheck_own_clan :
    warDeclarationCheck
      (some { id := 1, level := 3, members := 15, allyId := 0, dissolving := false })
      (some { id := 1, level := 3, members := 15, allyId := 0, dissolving := false })
      0 true false = .ownClan := by decide
theorem warDeclarationCheck_same_alliance :
    warDeclarationCheck
      (some { id := 1, level := 3, members := 15, allyId := 4, dissolving := false })
      (some { id := 2, level := 3, members := 15, allyId := 4, dissolving := false })
      0 true false = .sameAlliance := by decide
theorem warDeclarationCheck_different_alliance_ok :
    warDeclarationCheck
      (some { id := 1, level := 3, members := 15, allyId := 4, dissolving := false })
      (some { id := 2, level := 3, members := 15, allyId := 5, dissolving := false })
      0 true false = .ok := by decide
theorem warDeclarationCheck_zero_alliance_not_same :
    warDeclarationCheck
      (some { id := 1, level := 3, members := 15, allyId := 0, dissolving := false })
      (some { id := 2, level := 3, members := 15, allyId := 0, dissolving := false })
      0 true false = .ok := by decide
theorem warDeclarationCheck_manual_requires_members :
    warDeclarationCheck
      (some { id := 1, level := 3, members := 1, allyId := 0, dissolving := false })
      (some { id := 2, level := 3, members := 1, allyId := 0, dissolving := false })
      0 true false = .clanMembers := by decide
theorem warDeclarationCheck_declarer_requires_members :
    warDeclarationCheck
      (some { id := 1, level := 3, members := 14, allyId := 0, dissolving := false })
      (some { id := 2, level := 3, members := 15, allyId := 0, dissolving := false })
      0 true false = .clanMembers := by decide
theorem warDeclarationCheck_target_requires_members :
    warDeclarationCheck
      (some { id := 1, level := 3, members := 15, allyId := 0, dissolving := false })
      (some { id := 2, level := 3, members := 14, allyId := 0, dissolving := false })
      0 true false = .clanMembers := by decide
theorem warDeclarationCheck_replying_target_small :
    warDeclarationCheck
      (some { id := 1, level := 3, members := 15, allyId := 0, dissolving := false })
      (some { id := 2, level := 3, members := 5, allyId := 0, dissolving := false })
      0 true true = .ok := by decide
theorem warDeclarationCheck_reply_still_checks_declarer :
    warDeclarationCheck
      (some { id := 1, level := 3, members := 14, allyId := 0, dissolving := false })
      (some { id := 2, level := 3, members := 5, allyId := 0, dissolving := false })
      0 true true = .clanMembers := by decide
theorem warDeclarationCheck_admin_switch_disables_members :
    warDeclarationCheck
      (some { id := 1, level := 3, members := 1, allyId := 0, dissolving := false })
      (some { id := 2, level := 3, members := 1, allyId := 0, dissolving := false })
      0 false false = .ok := by decide
theorem warDeclarationCheck_limit_boundary :
    warDeclarationCheck
      (some { id := 1, level := 3, members := 15, allyId := 0, dissolving := false })
      (some { id := 2, level := 3, members := 15, allyId := 0, dissolving := false })
      29 true false = .ok ∧
    warDeclarationCheck
      (some { id := 1, level := 3, members := 15, allyId := 0, dissolving := false })
      (some { id := 2, level := 3, members := 15, allyId := 0, dissolving := false })
      30 true false = .warLimit := by decide
theorem warDeclarationCheck_dissolving_and_level :
    warDeclarationCheck
      (some { id := 1, level := 3, members := 15, allyId := 0, dissolving := true })
      (some { id := 2, level := 3, members := 15, allyId := 0, dissolving := false })
      0 true false = .clanDissolving ∧
    warDeclarationCheck
      (some { id := 1, level := 2, members := 15, allyId := 0, dissolving := false })
      (some { id := 2, level := 3, members := 15, allyId := 0, dissolving := false })
      0 true false = .clanLevel ∧
    warDeclarationCheck
      (some { id := 1, level := 3, members := 15, allyId := 0, dissolving := false })
      (some { id := 2, level := 2, members := 15, allyId := 0, dissolving := false })
      0 true false = .clanLevel := by decide

theorem warPrivilegeOk_known :
    warPrivilegeOk true 0 = true ∧ warPrivilegeOk false 1024 = true ∧
    warPrivilegeOk false 0 = false ∧ warPrivilegeOk false 1 = false := by decide

theorem warDeclarePermitted_iff (clan target : Option WarClanRef) (outgoingCount : Nat)
    (isLeader : Bool) (privileges : Nat) (memberCountEnabled replying : Bool) :
    warDeclarePermitted clan target outgoingCount isLeader privileges memberCountEnabled replying = true ↔
    warPrivilegeOk isLeader privileges = true ∧
    warDeclarationAllowedState clan target outgoingCount memberCountEnabled replying = true := by
  unfold warDeclarePermitted
  by_cases hp : warPrivilegeOk isLeader privileges = true
  · simp only [hp, Bool.true_and, decide_eq_true_eq]
    simpa using (warDeclarationCheck_ok_iff clan target outgoingCount memberCountEnabled replying)
  · have hp' : warPrivilegeOk isLeader privileges = false := by
      cases h : warPrivilegeOk isLeader privileges with
      | false => rfl
      | true => exact absurd h hp
    simp [hp']

theorem warDeclarePermitted_known :
    warDeclarePermitted
      (some { id := 1, level := 3, members := 15, allyId := 0, dissolving := false })
      (some { id := 2, level := 3, members := 15, allyId := 0, dissolving := false })
      0 true 0 true false = true ∧
    warDeclarePermitted
      (some { id := 1, level := 3, members := 15, allyId := 0, dissolving := false })
      (some { id := 2, level := 3, members := 15, allyId := 0, dissolving := false })
      0 false 1024 true false = true ∧
    warDeclarePermitted
      (some { id := 1, level := 3, members := 15, allyId := 0, dissolving := false })
      (some { id := 2, level := 3, members := 15, allyId := 0, dissolving := false })
      0 false 0 true false = false := by decide

/-! ## Directed clan-war state, relation and history -/

theorem emptyWarState_neutral (a b : Nat) : warDeclActive emptyWarState a b = false := rfl
theorem warDeclare_active (store : WarState) (a b : Nat) :
    warDeclActive (warDeclare store a b) a b = true := by
  simp [warDeclActive, warDeclare]
theorem warDeclare_revision (store : WarState) (a b : Nat) :
    pairRevision (warDeclare store a b) a b = pairRevision store a b + 1 := by
  simp [pairRevision, warDeclare]
theorem warDeclare_preserves_other (store : WarState) (a b c d : Nat)
    (h : ¬ (c = a ∧ d = b)) :
    warDeclActive (warDeclare store a b) c d = warDeclActive store c d := by
  unfold warDeclActive warDeclare
  simp only [if_neg h]
theorem warDeclare_history (store : WarState) (a b : Nat) :
    (warDeclare store a b).history = store.history ++ [(a, b)] := rfl
theorem warDeclare_history_length (store : WarState) (a b : Nat) :
    (warDeclare store a b).history.length = store.history.length + 1 := by
  simp [warDeclare]
theorem warDeclare_history_append_only (store : WarState) (a b : Nat) :
    ∃ rest : List (Nat × Nat), (warDeclare store a b).history = store.history ++ rest := by
  exact ⟨[(a, b)], rfl⟩

theorem warWithdraw_deactivates (store : WarState) (a b : Nat) :
    warDeclActive (warWithdraw store a b) a b = false := by
  simp [warDeclActive, warWithdraw]
theorem warWithdraw_preserves_other (store : WarState) (a b c d : Nat)
    (h : ¬ (c = a ∧ d = b)) :
    warDeclActive (warWithdraw store a b) c d = warDeclActive store c d := by
  unfold warDeclActive warWithdraw
  simp only [if_neg h]
theorem warWithdraw_opposite (store : WarState) (a b : Nat) (h : a ≠ b) :
    warDeclActive (warWithdraw store a b) b a = warDeclActive store b a := by
  apply warWithdraw_preserves_other
  intro hc
  exact h hc.1.symm
theorem warWithdraw_history (store : WarState) (a b : Nat) :
    (warWithdraw store a b).history = store.history := rfl
theorem warWithdraw_both_sides :
    warDeclActive (warWithdraw (warWithdraw (warDeclare (warDeclare emptyWarState 1 2) 2 1) 1 2) 2 1) 1 2 = false ∧
    warDeclActive (warWithdraw (warWithdraw (warDeclare (warDeclare emptyWarState 1 2) 2 1) 1 2) 2 1) 2 1 = false := by decide

theorem warCloseClan_closes_from (store : WarState) (c d : Nat) :
    warDeclActive (warCloseClan store c) c d = false := by
  simp [warDeclActive, warCloseClan]
theorem warCloseClan_closes_to (store : WarState) (c d : Nat) :
    warDeclActive (warCloseClan store c) d c = false := by
  simp [warDeclActive, warCloseClan]
theorem warCloseClan_preserves_other (store : WarState) (c a b : Nat)
    (h1 : a ≠ c) (h2 : b ≠ c) :
    warDeclActive (warCloseClan store c) a b = warDeclActive store a b := by
  unfold warDeclActive warCloseClan
  have h : ¬ (a = c ∨ b = c) := by omega
  simp only [if_neg h]
theorem warCloseClan_history (store : WarState) (c : Nat) :
    (warCloseClan store c).history = store.history := rfl
theorem warCloseClan_closes_incident :
    warDeclActive (warCloseClan (warDeclare (warDeclare emptyWarState 1 2) 2 1) 2) 1 2 = false ∧
    warDeclActive (warCloseClan (warDeclare (warDeclare emptyWarState 1 2) 2 1) 2) 2 1 = false := by decide

theorem warStateRelation_mutual_iff (store : WarState) (a b : Nat) :
    warStateRelation store a b = "mutual" ↔
      warDeclActive store a b = true ∧ warDeclActive store b a = true := by
  unfold warStateRelation warRelationName
  cases ha : warDeclActive store a b <;> cases hb : warDeclActive store b a <;>
    simp_all

theorem warStateRelation_states (store : WarState) (a b : Nat) :
    (warStateRelation store a b = "neutral" ↔
      warDeclActive store a b = false ∧ warDeclActive store b a = false) ∧
    (warStateRelation store a b = "outgoing" ↔
      warDeclActive store a b = true ∧ warDeclActive store b a = false) ∧
    (warStateRelation store a b = "incoming" ↔
      warDeclActive store a b = false ∧ warDeclActive store b a = true) := by
  unfold warStateRelation warRelationName
  cases ha : warDeclActive store a b <;> cases hb : warDeclActive store b a <;>
    simp_all

theorem warDeclare_back_makes_mutual (store : WarState) (a b : Nat) :
    warStateRelation (warDeclare (warDeclare store a b) b a) a b = "mutual" := by
  rw [warStateRelation_mutual_iff]
  by_cases h : a = b
  · subst h
    constructor <;> simp [warDeclActive, warDeclare]
  · constructor
    · simp [warDeclActive, warDeclare, h]
    · simp [warDeclActive, warDeclare, h]

theorem warStateRevision_eq_max (store : WarState) (a b : Nat) :
    warStateRevision store a b = max (pairRevision store a b) (pairRevision store b a) := rfl
theorem warStateRevision_ge_left (store : WarState) (a b : Nat) :
    pairRevision store a b ≤ warStateRevision store a b := by
  unfold warStateRevision warRevision; exact Nat.le_max_left _ _
theorem warStateRevision_ge_right (store : WarState) (a b : Nat) :
    pairRevision store b a ≤ warStateRevision store a b := by
  unfold warStateRevision warRevision; exact Nat.le_max_right _ _

/-! ## Quartering handoff and war timing policy -/

theorem quarteringInput_iff (outgoing incoming festival : Bool) :
    quarteringInput outgoing incoming festival = true ↔
      outgoing = true ∨ incoming = true ∨ festival = true := by
  unfold quarteringInput; simp [Bool.or_eq_true, or_assoc]
theorem quarteringInput_outgoing_only : quarteringInput true false false = true := by decide
theorem quarteringInput_incoming_only : quarteringInput false true false = true := by decide
theorem quarteringInput_festival_only : quarteringInput false false true = true := by decide
theorem quarteringInput_mutual_not_required :
    quarteringInput (warDeclActive (warDeclare emptyWarState 1 2) 1 2) false false = true ∧
    warDeclActive (warDeclare emptyWarState 1 2) 2 1 = false := by decide

theorem warTimeoutSec_eq : warTimeoutSec = 86400 := rfl
theorem warTimeoutSec_hours : warTimeoutSec = 24 * 60 * 60 := by decide
theorem warTimeoutMs_eq : warTimeoutMs = 86400000 := by decide
theorem publicRedeclareCooldownSec_eq : publicRedeclareCooldownSec = 432000 := rfl
theorem publicRedeclareCooldownSec_days : publicRedeclareCooldownSec = 5 * 86400 := by decide

theorem warExpired_false_without_auto (timing : WarTiming) (h : timing.autoExpiry = false)
    (start now : Nat) : warExpired timing start now = false := by
  unfold warExpired; simp [h]
theorem warExpired_iff (timing : WarTiming) (h : timing.autoExpiry = true) (start now : Nat) :
    warExpired timing start now = true ↔ start + timing.durationMs ≤ now := by
  unfold warExpired; simp [h]
theorem warExpired_boundary :
    warExpired { autoExpiry := true, durationMs := 100, redeclareCooldownMs := 0 } 1000 1100 = true ∧
    warExpired { autoExpiry := true, durationMs := 100, redeclareCooldownMs := 0 } 1000 1099 = false := by decide
theorem warExpired_monotone (timing : WarTiming) (start now1 now2 : Nat) (h : now1 ≤ now2)
    (he : warExpired timing start now1 = true) : warExpired timing start now2 = true := by
  unfold warExpired at he ⊢
  simp only [Bool.and_eq_true, decide_eq_true_eq] at he ⊢
  exact ⟨he.1, by omega⟩
theorem redeclareAllowed_iff (timing : WarTiming) (withdrawnAt now : Nat) :
    redeclareAllowed timing withdrawnAt now = true ↔
      withdrawnAt + timing.redeclareCooldownMs ≤ now := by
  unfold redeclareAllowed; simp
theorem redeclareAllowed_boundary :
    redeclareAllowed { autoExpiry := false, durationMs := 0, redeclareCooldownMs := 600 } 1000 1600 = true ∧
    redeclareAllowed { autoExpiry := false, durationMs := 0, redeclareCooldownMs := 600 } 1000 1599 = false := by decide
theorem redeclareAllowed_zero_cooldown (withdrawnAt now : Nat) (h : withdrawnAt ≤ now) :
    redeclareAllowed { autoExpiry := false, durationMs := 0, redeclareCooldownMs := 0 }
      withdrawnAt now = true := by
  unfold redeclareAllowed; simp; omega
theorem redeclareAllowed_monotone (timing : WarTiming) (withdrawnAt now1 now2 : Nat)
    (h : now1 ≤ now2) (ha : redeclareAllowed timing withdrawnAt now1 = true) :
    redeclareAllowed timing withdrawnAt now2 = true := by
  unfold redeclareAllowed at ha ⊢
  simp only [decide_eq_true_eq] at ha ⊢
  omega

/-! ## Alliance identity and relation predicates -/

theorem identityFields_eq : identityFields = ["allyId", "allyName", "allyCrestId"] := rfl
theorem normalizeIdentity_allyId (c : ClanIdentity) : (normalizeIdentity c).allyId = c.allyId := rfl
theorem normalizeIdentity_allyName (c : ClanIdentity) : (normalizeIdentity c).allyName = c.allyName := rfl
theorem normalizeIdentity_allyCrestId (c : ClanIdentity) :
    (normalizeIdentity c).allyCrestId = c.allyCrestId := rfl

theorem isCastleClan_direct : isCastleClan [7, 9] 7 7 = true := by decide
theorem isCastleClan_via_alliance : isCastleClan [7, 9] 9 7 = true := by decide
theorem isCastleClan_other_alliance : isCastleClan [7, 9] 10 7 = false := by decide
theorem isCastleClan_no_owner : isCastleClan [7, 9] 0 7 = false := by decide
theorem isCastleClan_empty_alliance : isCastleClan [] 10 7 = false := by decide
theorem isCastleClan_ally_member_is_castle_clan :
    isCastleClan [3, 7, 9] 9 3 = true := by decide

theorem castleClanDawnOnly_known :
    castleClanDawnOnly true 2 true 2 = true ∧
    castleClanDawnOnly true 2 true 1 = false ∧
    castleClanDawnOnly true 2 false 1 = true ∧
    castleClanDawnOnly true 1 true 1 = true ∧
    castleClanDawnOnly false 2 true 1 = true := by decide
theorem castleClanDawnOnly_iff (castleRules : Bool) (rank : Nat) (castleClan : Bool) (side : Nat) :
    castleClanDawnOnly castleRules rank castleClan side = false ↔
      castleRules = true ∧ 2 ≤ rank ∧ castleClan = true ∧ side ≠ 2 := by
  unfold castleClanDawnOnly
  by_cases h1 : castleRules = true
  · by_cases h2 : 2 ≤ rank
    · by_cases h3 : castleClan = true
      · by_cases h4 : side = 2
        · simp [h1, h2, h3, h4]
        · simp [h1, h2, h3, h4]
      · have h3' : castleClan = false := by cases castleClan <;> simp_all
        simp [h1, h2, h3']
    · have h2' : ¬ (2 ≤ rank) := h2
      simp [h1, h2']
  · have h1' : castleRules = false := by cases castleRules <;> simp_all
    simp [h1']

/-! ## Name normalization/validation, level-cost table and quartering bridge -/

theorem trimFront_length_le (l : List Nat) : (trimFront l).length ≤ l.length := by
  induction l with
  | nil => simp [trimFront]
  | cons c rest ih =>
    cases hc : isRuntimeWhitespace c with
    | true =>
      have hstep : trimFront (c :: rest) = trimFront rest := by simp [trimFront, hc]
      rw [hstep, List.length_cons]
      omega
    | false =>
      have hstep : trimFront (c :: rest) = c :: rest := by simp [trimFront, hc]
      rw [hstep]
      exact Nat.le_refl _
theorem trimBack_length_le (l : List Nat) : (trimBack l).length ≤ l.length := by
  unfold trimBack
  have h := trimFront_length_le l.reverse
  simpa using h
theorem normalizeName_length_le (l : List Nat) : (normalizeName l).length ≤ l.length := by
  unfold normalizeName
  exact Nat.le_trans (trimBack_length_le _) (trimFront_length_le _)
theorem trimFront_idempotent (l : List Nat) : trimFront (trimFront l) = trimFront l := by
  induction l with
  | nil => rfl
  | cons c rest ih =>
    cases hc : isRuntimeWhitespace c with
    | true =>
      have hstep : trimFront (c :: rest) = trimFront rest := by simp [trimFront, hc]
      rw [hstep, ih]
    | false =>
      have hstep : trimFront (c :: rest) = c :: rest := by simp [trimFront, hc]
      rw [hstep, hstep]
theorem trimFront_append_nonws (xs : List Nat) {c : Nat} (h : isRuntimeWhitespace c = false) :
    trimFront (xs ++ [c]) = trimFront xs ++ [c] := by
  induction xs with
  | nil => simp [trimFront, h]
  | cons x rest ih =>
    cases hx : isRuntimeWhitespace x with
    | true =>
      rw [List.cons_append]
      have hstep : trimFront (x :: (rest ++ [c])) = trimFront (rest ++ [c]) := by simp [trimFront, hx]
      have hstep2 : trimFront (x :: rest) = trimFront rest := by simp [trimFront, hx]
      rw [hstep, ih, hstep2]
    | false =>
      simp [List.cons_append, trimFront, hx]
theorem trimBack_cons_nonws (c : Nat) (rest : List Nat) (h : isRuntimeWhitespace c = false) :
    trimBack (c :: rest) = c :: trimBack rest := by
  unfold trimBack
  rw [List.reverse_cons, trimFront_append_nonws rest.reverse h]
  simp [List.reverse_append]
theorem trimBack_idempotent (l : List Nat) : trimBack (trimBack l) = trimBack l := by
  unfold trimBack
  rw [List.reverse_reverse, trimFront_idempotent]
theorem trimFront_head_nonws (l : List Nat) {c : Nat} {rest : List Nat}
    (h : trimFront l = c :: rest) : isRuntimeWhitespace c = false := by
  induction l with
  | nil => simp [trimFront] at h
  | cons x xs ih =>
    cases hx : isRuntimeWhitespace x with
    | true =>
      have hstep : trimFront (x :: xs) = trimFront xs := by simp [trimFront, hx]
      rw [hstep] at h
      exact ih h
    | false =>
      have hstep : trimFront (x :: xs) = x :: xs := by simp [trimFront, hx]
      rw [hstep] at h
      simp only [List.cons.injEq] at h
      rcases h with ⟨rfl, _⟩
      exact hx
theorem normalizeName_idempotent (l : List Nat) :
    normalizeName (normalizeName l) = normalizeName l := by
  unfold normalizeName
  cases h : trimFront l with
  | nil => simp [trimBack, trimFront]
  | cons c rest =>
    have hc : isRuntimeWhitespace c = false := trimFront_head_nonws l h
    rw [trimBack_cons_nonws c rest hc]
    have htf : trimFront (c :: trimBack rest) = c :: trimBack rest := by
      show (if isRuntimeWhitespace c then trimFront (trimBack rest) else c :: trimBack rest) =
        c :: trimBack rest
      simp [hc]
    rw [htf, trimBack_cons_nonws c (trimBack rest) hc, trimBack_idempotent]
theorem normalizeName_known :
    normalizeName [32, 32, 65, 108, 112, 104, 97, 48, 49, 32, 32] = [65, 108, 112, 104, 97, 48, 49] ∧
    normalizeName [65279, 65, 66, 65279] = [65, 66] ∧
    normalizeName [32, 65279, 9] = [] ∧
    normalizeName [65, 32, 66] = [65, 32, 66] ∧
    normalizeName [133, 65, 66, 133] = [65, 66] := by decide

theorem validateName_eq_ok_iff (units : List Nat) (out : List Nat) :
    validateName units = .ok out ↔
      out = normalizeName units ∧ nameValid (normalizeName units) = true := by
  unfold validateName nameValid nameLengthValid
  by_cases h1 : (normalizeName units).length < 2
  · have h2 : ¬ (2 ≤ (normalizeName units).length) := by omega
    simp [h1, h2]
  · by_cases h2 : 16 < (normalizeName units).length
    · have h3 : ¬ ((normalizeName units).length ≤ 16) := by omega
      simp [h1, h2, h3]
    · have h3 : 2 ≤ (normalizeName units).length := by omega
      have h4 : (normalizeName units).length ≤ 16 := by omega
      cases hc : nameCharsValid (normalizeName units) with
      | true => simp [h1, h2, hc, h3, h4, eq_comm]
      | false => simp [h1, h2, hc, h3, h4]
theorem validateName_too_short {units : List Nat} (h : (normalizeName units).length < 2) :
    validateName units = .error "name_too_short" := by
  unfold validateName; simp [h]
theorem validateName_too_long {units : List Nat}
    (h1 : ¬ (normalizeName units).length < 2) (h2 : 16 < (normalizeName units).length) :
    validateName units = .error "name_too_long" := by
  unfold validateName; simp [h1, h2]
theorem validateName_invalid {units : List Nat}
    (h1 : ¬ (normalizeName units).length < 2) (h2 : ¬ 16 < (normalizeName units).length)
    (h3 : nameCharsValid (normalizeName units) = false) :
    validateName units = .error "name_invalid" := by
  unfold validateName; simp [h1, h2, h3]
theorem validateName_known_ok :
    validateName [32, 32, 65, 108, 112, 104, 97, 48, 49, 32, 32] = .ok [65, 108, 112, 104, 97, 48, 49] ∧
    validateName [65279, 65, 108, 112, 104, 97, 48, 49] = .ok [65, 108, 112, 104, 97, 48, 49] ∧
    validateName [133, 65, 108, 112, 104, 97, 48, 49, 133] = .ok [65, 108, 112, 104, 97, 48, 49] := by
  refine ⟨?_, ?_, ?_⟩ <;> (rw [validateName_eq_ok_iff]; decide)
theorem validateName_known_errors :
    validateName [97] = .error "name_too_short" ∧
    validateName [32, 32] = .error "name_too_short" ∧
    validateName [65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79, 80, 81] =
      .error "name_too_long" ∧
    validateName [67, 108, 97, 110, 95, 49] = .error "name_invalid" ∧
    validateName [65, 32, 66] = .error "name_invalid" ∧
    validateName [196, 108, 112, 104, 97] = .error "name_invalid" := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_⟩
  · apply validateName_too_short; decide
  · apply validateName_too_short; decide
  · apply validateName_too_long <;> decide
  · apply validateName_invalid <;> decide
  · apply validateName_invalid <;> decide
  · apply validateName_invalid <;> decide

theorem levelCost_exhaustive (level : Nat) :
    (level = 0 ∧ levelSp 0 = 30000 ∧ levelAdena 0 = 650000 ∧ levelProofItem 0 = none) ∨
    (level = 1 ∧ levelSp 1 = 150000 ∧ levelAdena 1 = 2500000 ∧ levelProofItem 1 = none) ∨
    (level = 2 ∧ levelSp 2 = 500000 ∧ levelAdena 2 = 0 ∧ levelProofItem 2 = some 1419) ∨
    (level = 3 ∧ levelSp 3 = 1400000 ∧ levelAdena 3 = 0 ∧ levelProofItem 3 = some 3874) ∨
    (level = 4 ∧ levelSp 4 = 3500000 ∧ levelAdena 4 = 0 ∧ levelProofItem 4 = some 3870) ∨
    (5 ≤ level ∧ levelSp level = 0 ∧ levelAdena level = 0 ∧ levelProofItem level = none) := by
  by_cases h0 : level = 0
  · subst h0; decide
  · by_cases h1 : level = 1
    · subst h1; decide
    · by_cases h2 : level = 2
      · subst h2; decide
      · by_cases h3 : level = 3
        · subst h3; decide
        · by_cases h4 : level = 4
          · subst h4; decide
          · have h5 : 5 ≤ level := by omega
            have hsp : levelSp level = 0 := by unfold levelSp; split <;> omega
            have had : levelAdena level = 0 := by unfold levelAdena; split <;> omega
            have hpi : levelProofItem level = none := by
              unfold levelProofItem
              by_cases h2' : level = 2
              · exact absurd h2' h2
              · by_cases h3' : level = 3
                · exact absurd h3' h3
                · by_cases h4' : level = 4
                  · exact absurd h4' h4
                  · simp [h2', h3', h4']
            exact Or.inr (Or.inr (Or.inr (Or.inr (Or.inr ⟨h5, hsp, had, hpi⟩))))

theorem resolveKillerClan_isSummon (killerClan summonerClan : Nat) :
    resolveKillerClan true killerClan summonerClan = summonerClan := rfl
theorem resolveKillerClan_isKiller (killerClan summonerClan : Nat) :
    resolveKillerClan false killerClan summonerClan = killerClan := rfl
theorem quarteringForDeath_iff (isSummon : Bool) (killerClan summonerClan victimClan : Nat)
    (festival : Bool) (store : WarState) :
    quarteringForDeath isSummon killerClan summonerClan victimClan festival store = true ↔
      warDeclActive store (resolveKillerClan isSummon killerClan summonerClan) victimClan = true ∨
      warDeclActive store victimClan (resolveKillerClan isSummon killerClan summonerClan) = true ∨
      festival = true := by
  unfold quarteringForDeath quarteringInput
  simp [Bool.or_eq_true, or_assoc]
theorem quarteringForDeath_outgoing_only :
    quarteringForDeath false 1 0 2 false (warDeclare emptyWarState 1 2) = true := by decide
theorem quarteringForDeath_incoming_only :
    quarteringForDeath false 1 0 2 false (warDeclare emptyWarState 2 1) = true := by decide
theorem quarteringForDeath_mutual_not_required :
    warDeclActive (warDeclare emptyWarState 1 2) 2 1 = false ∧
    quarteringForDeath false 1 0 2 false (warDeclare emptyWarState 1 2) = true := by decide
theorem quarteringForDeath_festival_only :
    quarteringForDeath false 1 0 2 true emptyWarState = true := by decide
theorem quarteringForDeath_summon_uses_owner :
    quarteringForDeath true 3 1 2 false (warDeclare emptyWarState 1 2) = true ∧
    quarteringForDeath true 3 1 2 false (warDeclare emptyWarState 3 2) = false := by decide
theorem quarteringForDeath_no_war_no_festival :
    quarteringForDeath false 1 0 2 false emptyWarState = false := by decide
theorem deathPenaltyContextOf_quarterPenalty_iff (isSummon : Bool) (killerClan summonerClan
    victimClan : Nat) (festival : Bool) (store : WarState) :
    (deathPenaltyContextOf isSummon killerClan summonerClan victimClan festival store).quarterPenalty = true ↔
      quarteringForDeath isSummon killerClan summonerClan victimClan festival store = true := by
  unfold deathPenaltyContextOf quarteringForDeath quarteringInput
  unfold C4Spec.DeathPenalty.DeathPenaltyContext.quarterPenalty
  rfl
theorem deathPenaltyContextOf_clanWar (isSummon : Bool) (killerClan summonerClan victimClan : Nat)
    (festival : Bool) (store : WarState) :
    (deathPenaltyContextOf isSummon killerClan summonerClan victimClan festival store).clanWar =
      (warDeclActive store (resolveKillerClan isSummon killerClan summonerClan) victimClan ||
        warDeclActive store victimClan (resolveKillerClan isSummon killerClan summonerClan)) := rfl

/-! ## D5 auto-attackable link and war-bit characterization -/

theorem war_declaration_autoAttackable {store : WarState} {a b : Nat}
    (h : warDeclActive store a b = true ∨ warDeclActive store b a = true) :
    C4Spec.PvpParty.autoAttackable false false false false false false false false false false
      false false false (warDeclActive store a b || warDeclActive store b a) false false = true := by
  have hb : (warDeclActive store a b || warDeclActive store b a) = true := by
    rcases h with h | h <;> simp [h]
  simp [C4Spec.PvpParty.autoAttackable, hb]
theorem warBits_declared_iff (outgoing incoming : Bool) :
    bitSet (warBits outgoing incoming) warDeclaredBit = outgoing := by
  cases outgoing <;> cases incoming <;> decide
theorem warBits_mutual_iff (outgoing incoming : Bool) :
    bitSet (warBits outgoing incoming) warMutualBit = (outgoing && incoming) := by
  cases outgoing <;> cases incoming <;> decide
theorem warBits_full_spec (outgoing incoming : Bool) :
    warBits outgoing incoming =
      (if outgoing then 65536 else 0) + (if outgoing && incoming then 32768 else 0) := rfl
theorem warBits_incoming_only_zero : warBits false true = 0 := rfl

theorem asciiLower_known :
    asciiLower 65 = 97 ∧ asciiLower 90 = 122 ∧ asciiLower 97 = 97 ∧
    asciiLower 48 = 48 ∧ asciiLower 64 = 64 ∧ asciiLower 91 = 91 := by decide
theorem namesEqualCI_iff (a b : List Nat) :
    namesEqualCI a b = true ↔ lowerUnits (normalizeName a) = lowerUnits (normalizeName b) := by
  unfold namesEqualCI; simp
theorem namesEqualCI_padded : namesEqualCI [65, 108, 112, 104, 97, 48, 49] [32, 32, 97, 108, 112, 104, 97, 48, 49, 32, 32] = true := by decide
theorem namesEqualCI_refl (a : List Nat) : namesEqualCI a a = true := by
  rw [namesEqualCI_iff]
theorem namesEqualCI_symm {a b : List Nat} (h : namesEqualCI a b = true) :
    namesEqualCI b a = true := by
  rw [namesEqualCI_iff] at h ⊢
  exact h.symm
theorem namesEqualCI_alpha01 :
    namesEqualCI [65, 108, 112, 104, 97, 48, 49] [97, 108, 112, 104, 97, 48, 49] = true := by decide
theorem namesEqualCI_distinct :
    namesEqualCI [65, 108, 112, 104, 97] [66, 101, 116, 97] = false := by decide
theorem createCheck_ci_duplicate {units existing : List Nat}
    (hvalid : nameValid (normalizeName units) = true)
    (hci : namesEqualCI existing units = true) :
    createCheck units 10 0 0 0 1000 (!namesEqualCI existing units) = .nameExists := by
  have hci' : namesEqualCI existing units = true := hci
  have hnc : nameCheck (normalizeName units) = .ok :=
    (nameCheck_ok_iff (normalizeName units)).mpr hvalid
  simp [createCheck, hci', hnc]

theorem joinedMember_fields (clanId : Nat) (m : MemberRecord) :
    (joinedMember clanId m).clanId = clanId ∧ (joinedMember clanId m).privileges = 0 ∧
    (joinedMember clanId m).title = [] ∧ (joinedMember clanId m).joinExpiry = 0 ∧
    (joinedMember clanId m).createExpiry = 0 := by
  simp [joinedMember]
theorem autoAnswer_one_iff (playerAutopilot joinClanAllowed characterLeaving : Bool) :
    autoAnswer playerAutopilot joinClanAllowed characterLeaving = 1 ↔
      playerAutopilot = false ∨ (joinClanAllowed = true ∧ characterLeaving = false) := by
  unfold autoAnswer
  cases playerAutopilot <;> cases joinClanAllowed <;> cases characterLeaving <;> decide
theorem autoAnswer_zero_iff (playerAutopilot joinClanAllowed characterLeaving : Bool) :
    autoAnswer playerAutopilot joinClanAllowed characterLeaving = 0 ↔
      playerAutopilot = true ∧ (joinClanAllowed = false ∨ characterLeaving = true) := by
  unfold autoAnswer
  cases playerAutopilot <;> cases joinClanAllowed <;> cases characterLeaving <;> decide
theorem acceptCommit_consumes_pending (code : AcceptCode) (clanId : Nat) (pending : Bool)
    (m : MemberRecord) :
    (acceptCommit code clanId pending m).pending = false := by
  unfold acceptCommit
  by_cases hp : pending = true <;> by_cases hc : code = .ok <;> simp [hp, hc]
theorem acceptCommit_member_iff (code : AcceptCode) (clanId : Nat) (pending : Bool)
    (m : MemberRecord) :
    (acceptCommit code clanId pending m).member.isSome = true ↔ pending = true ∧ code = .ok := by
  unfold acceptCommit
  by_cases hp : pending = true <;> by_cases hc : code = .ok <;> simp [hp, hc]
theorem acceptCommit_ok (clanId : Nat) (m : MemberRecord) :
    acceptCommit .ok clanId true m =
      { pending := false, member := some (joinedMember clanId m) } := by
  simp [acceptCommit]
theorem acceptCommit_pending_false (code : AcceptCode) (clanId : Nat) (m : MemberRecord) :
    acceptCommit code clanId false m = { pending := false, member := none } := by
  simp [acceptCommit]
theorem acceptCommit_reject (code : AcceptCode) (clanId : Nat) (m : MemberRecord)
    (h : code ≠ .ok) :
    acceptCommit code clanId true m = { pending := false, member := none } := by
  unfold acceptCommit; simp [h]
theorem acceptCommit_decline_leaves_member (m : MemberRecord) (clanId : Nat) :
    acceptCommit .declined clanId true m = { pending := false, member := none } := by
  apply acceptCommit_reject; decide
theorem acceptCommit_single_use (code : AcceptCode) (clanId : Nat) (pending : Bool)
    (m : MemberRecord) :
    (acceptCommit .ok clanId (acceptCommit code clanId pending m).pending m).member = none := by
  unfold acceptCommit
  by_cases hp : pending = true <;> by_cases hc : code = .ok <;> simp [hp, hc]

end C4Spec.Proofs.Clan
