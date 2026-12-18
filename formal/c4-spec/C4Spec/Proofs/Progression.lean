import C4Spec.Progression

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Progression

open C4Spec.Progression

theorem c4MaxLevel_eq : c4MaxLevel = 78 := rfl

theorem effectiveLevelCap_eq_min (maxLevel contentCap : Nat) :
    effectiveLevelCap maxLevel contentCap = Nat.min maxLevel contentCap := rfl

theorem effectiveLevelCap_le_left (maxLevel contentCap : Nat) :
    effectiveLevelCap maxLevel contentCap ≤ maxLevel := by
  unfold effectiveLevelCap
  exact Nat.min_le_left maxLevel contentCap

theorem effectiveLevelCap_le_right (maxLevel contentCap : Nat) :
    effectiveLevelCap maxLevel contentCap ≤ contentCap := by
  unfold effectiveLevelCap
  exact Nat.min_le_right maxLevel contentCap

theorem effectiveLevelCap_c4 (maxLevel contentCap : Nat)
    (hpos : 1 ≤ contentCap) (hle : contentCap ≤ maxLevel)
    (hc4 : maxLevel ≤ c4MaxLevel) :
    effectiveLevelCap maxLevel contentCap = contentCap ∧
      1 ≤ effectiveLevelCap maxLevel contentCap ∧
      effectiveLevelCap maxLevel contentCap ≤ 78 := by
  unfold c4MaxLevel at hc4
  unfold effectiveLevelCap
  simp only [Nat.min_def]
  split
  · omega
  · omega

theorem clampLevel_eq_max_min (level cap : Nat) :
    clampLevel level cap = Nat.max 1 (Nat.min level cap) := rfl

theorem clampLevel_spec (level cap : Nat) (hcap : 1 ≤ cap) :
    1 ≤ clampLevel level cap ∧ clampLevel level cap ≤ cap ∧
      (1 ≤ level → level ≤ cap → clampLevel level cap = level) ∧
      (clampLevel level cap = 1 ∨ clampLevel level cap = level ∨
        clampLevel level cap = cap) := by
  unfold clampLevel
  simp only [Nat.min_def, Nat.max_def]
  repeat' split
  all_goals omega

theorem clampLevel_idempotent (level cap : Nat) :
    clampLevel (clampLevel level cap) cap = clampLevel level cap := by
  unfold clampLevel
  simp only [Nat.min_def, Nat.max_def]
  repeat' split
  all_goals omega

theorem clampLevel_monotone_level (level₁ level₂ cap : Nat)
    (hle : level₁ ≤ level₂) :
    clampLevel level₁ cap ≤ clampLevel level₂ cap := by
  unfold clampLevel
  simp only [Nat.min_def, Nat.max_def]
  repeat' split
  all_goals omega

theorem maximumAllowedExperience_def (capLevel : Nat) (thresholds : Nat → Nat) :
    maximumAllowedExperience capLevel thresholds =
      if thresholds capLevel = 0 then 0 else thresholds capLevel - 1 := rfl

theorem maximumAllowedExperience_le (capLevel : Nat) (thresholds : Nat → Nat) :
    maximumAllowedExperience capLevel thresholds ≤ thresholds capLevel := by
  unfold maximumAllowedExperience
  dsimp only
  by_cases h : thresholds capLevel = 0
  · simp [h]
  · simp [h]

theorem maximumAllowedExperience_add_one {capLevel : Nat} {thresholds : Nat → Nat}
    (hpos : 0 < thresholds capLevel) :
    maximumAllowedExperience capLevel thresholds + 1 = thresholds capLevel := by
  unfold maximumAllowedExperience
  dsimp only
  have hne : thresholds capLevel ≠ 0 := by omega
  simp [hne]
  omega

theorem validExperienceTable_zero {thresholds : Nat → Nat}
    (h : ValidExperienceTable thresholds) : thresholds 0 = 0 := h.1

theorem validExperienceTable_ge {thresholds : Nat → Nat}
    (h : ValidExperienceTable thresholds) (l : Nat) : l ≤ thresholds l := by
  induction l with
  | zero => simp [h.1]
  | succ l ih =>
      have hstep := h.2 l
      omega

theorem validExperienceTable_pos {thresholds : Nat → Nat}
    (h : ValidExperienceTable thresholds) {capLevel : Nat} (hcap : 1 ≤ capLevel) :
    0 < thresholds capLevel := by
  have := validExperienceTable_ge h capLevel
  omega

theorem maximumAllowedExperience_valid {thresholds : Nat → Nat}
    (h : ValidExperienceTable thresholds) {capLevel : Nat} (hcap : 1 ≤ capLevel) :
    maximumAllowedExperience capLevel thresholds + 1 = thresholds capLevel ∧
      maximumAllowedExperience capLevel thresholds = thresholds capLevel - 1 ∧
      maximumAllowedExperience capLevel thresholds < thresholds capLevel := by
  have hpos := validExperienceTable_pos h hcap
  have hadd := maximumAllowedExperience_add_one hpos
  exact ⟨hadd, by omega, by omega⟩

theorem clampTotalExperience_eq_min (totalExp maxAllowedExp : Nat) :
    clampTotalExperience totalExp maxAllowedExp = Nat.min totalExp maxAllowedExp := rfl

theorem clampTotalExperience_le_left (totalExp maxAllowedExp : Nat) :
    clampTotalExperience totalExp maxAllowedExp ≤ totalExp := by
  unfold clampTotalExperience
  exact Nat.min_le_left totalExp maxAllowedExp

theorem clampTotalExperience_le_right (totalExp maxAllowedExp : Nat) :
    clampTotalExperience totalExp maxAllowedExp ≤ maxAllowedExp := by
  unfold clampTotalExperience
  exact Nat.min_le_right totalExp maxAllowedExp

theorem applyAward_requested (currentExp requestedExp maxAllowedExp : Nat) :
    (applyAward currentExp requestedExp maxAllowedExp).requested = requestedExp := rfl

theorem applyAward_total_eq_min (currentExp requestedExp maxAllowedExp : Nat) :
    (applyAward currentExp requestedExp maxAllowedExp).totalExp =
      Nat.min (currentExp + requestedExp) maxAllowedExp := rfl

theorem applyAward_accepted_le_requested (currentExp requestedExp maxAllowedExp : Nat) :
    (applyAward currentExp requestedExp maxAllowedExp).accepted ≤ requestedExp := by
  unfold applyAward
  dsimp only
  simp only [Nat.min_def]
  repeat' split
  all_goals omega

theorem applyAward_conservation (currentExp requestedExp maxAllowedExp : Nat) :
    (applyAward currentExp requestedExp maxAllowedExp).accepted +
      (applyAward currentExp requestedExp maxAllowedExp).discarded = requestedExp := by
  unfold applyAward
  dsimp only
  simp only [Nat.min_def]
  repeat' split
  all_goals omega

theorem applyAward_total_le_max (currentExp requestedExp maxAllowedExp : Nat) :
    (applyAward currentExp requestedExp maxAllowedExp).totalExp ≤ maxAllowedExp := by
  unfold applyAward
  dsimp only
  simp only [Nat.min_def]
  repeat' split
  all_goals omega

theorem applyAward_total_le_sum (currentExp requestedExp maxAllowedExp : Nat) :
    (applyAward currentExp requestedExp maxAllowedExp).totalExp ≤
      currentExp + requestedExp := by
  unfold applyAward
  dsimp only
  simp only [Nat.min_def]
  repeat' split
  all_goals omega

theorem applyAward_total_ge_min_current (currentExp requestedExp maxAllowedExp : Nat) :
    Nat.min currentExp maxAllowedExp ≤
      (applyAward currentExp requestedExp maxAllowedExp).totalExp := by
  unfold applyAward
  dsimp only
  simp only [Nat.min_def]
  repeat' split
  all_goals omega

theorem applyAward_total_eq_current_add_accepted_or_zero
    (currentExp requestedExp maxAllowedExp : Nat) :
    (applyAward currentExp requestedExp maxAllowedExp).totalExp =
        currentExp + (applyAward currentExp requestedExp maxAllowedExp).accepted ∨
      ((applyAward currentExp requestedExp maxAllowedExp).totalExp = maxAllowedExp ∧
        (applyAward currentExp requestedExp maxAllowedExp).accepted = 0) := by
  unfold applyAward
  dsimp only
  simp only [Nat.min_def]
  repeat' split
  all_goals omega

theorem applyAward_current_le_max (currentExp requestedExp maxAllowedExp : Nat)
    (hcur : currentExp ≤ maxAllowedExp) :
    currentExp ≤ (applyAward currentExp requestedExp maxAllowedExp).totalExp ∧
      (applyAward currentExp requestedExp maxAllowedExp).totalExp =
        currentExp + (applyAward currentExp requestedExp maxAllowedExp).accepted ∧
      (applyAward currentExp requestedExp maxAllowedExp).accepted =
        Nat.min requestedExp (maxAllowedExp - currentExp) := by
  unfold applyAward
  dsimp only
  simp only [Nat.min_def]
  repeat' split
  all_goals omega

theorem applyAward_full_when_under_cap (currentExp requestedExp maxAllowedExp : Nat)
    (hfit : currentExp + requestedExp ≤ maxAllowedExp) :
    (applyAward currentExp requestedExp maxAllowedExp).totalExp =
        currentExp + requestedExp ∧
      (applyAward currentExp requestedExp maxAllowedExp).accepted = requestedExp ∧
      (applyAward currentExp requestedExp maxAllowedExp).discarded = 0 := by
  unfold applyAward
  dsimp only
  simp only [Nat.min_def]
  repeat' split
  all_goals omega

theorem applyAward_clamps_over_cap (currentExp requestedExp maxAllowedExp : Nat)
    (hover : maxAllowedExp < currentExp + requestedExp) :
    (applyAward currentExp requestedExp maxAllowedExp).totalExp = maxAllowedExp := by
  unfold applyAward
  dsimp only
  simp only [Nat.min_def]
  repeat' split
  all_goals omega

theorem applyAward_zero_request (currentExp maxAllowedExp : Nat) :
    (applyAward currentExp 0 maxAllowedExp).accepted = 0 ∧
      (applyAward currentExp 0 maxAllowedExp).discarded = 0 ∧
      (applyAward currentExp 0 maxAllowedExp).totalExp =
        Nat.min currentExp maxAllowedExp := by
  unfold applyAward
  dsimp only
  simp only [Nat.min_def]
  repeat' split
  all_goals omega

theorem scanFrom_ge_one (value : Nat) (thresholds : Nat → Nat) (n i res : Nat)
    (hres : 1 ≤ res) : 1 ≤ scanFrom value thresholds n i res := by
  induction n generalizing i res with
  | zero => simpa [scanFrom] using hres
  | succ n ih =>
      rw [scanFrom]
      by_cases hcond : thresholds i ≤ value
      · simp only [if_pos hcond]
        apply ih (i + 1) (i + 1)
        omega
      · simp only [if_neg hcond]
        exact ih (i + 1) res hres

theorem scanFrom_le (value : Nat) (thresholds : Nat → Nat) (n i res : Nat)
    (hres : res ≤ i + n) : scanFrom value thresholds n i res ≤ i + n := by
  induction n generalizing i res with
  | zero =>
      simp only [scanFrom]
      omega
  | succ n ih =>
      rw [scanFrom]
      by_cases hcond : thresholds i ≤ value
      · simp only [if_pos hcond]
        have h := ih (i + 1) (i + 1) (by omega : i + 1 ≤ i + 1 + n)
        omega
      · simp only [if_neg hcond]
        have h := ih (i + 1) res (by omega : res ≤ i + 1 + n)
        omega

theorem scanFrom_ge_initial (value : Nat) (thresholds : Nat → Nat) (n i res : Nat)
    (h : res ≤ i) : res ≤ scanFrom value thresholds n i res := by
  induction n generalizing i res with
  | zero => simp [scanFrom]
  | succ n ih =>
      rw [scanFrom]
      by_cases hcond : thresholds i ≤ value
      · simp only [if_pos hcond]
        have h1 := ih (i + 1) (i + 1) (Nat.le_refl (i + 1))
        omega
      · simp only [if_neg hcond]
        exact ih (i + 1) res (by omega)

theorem scanFrom_eq_res_of_no_match (value : Nat) (thresholds : Nat → Nat)
    (n i res : Nat)
    (hno : ∀ k, i ≤ k → k < i + n → value < thresholds k) :
    scanFrom value thresholds n i res = res := by
  induction n generalizing i res with
  | zero => rfl
  | succ n ih =>
      rw [scanFrom]
      have hnot : ¬ thresholds i ≤ value := by
        have h := hno i (Nat.le_refl i) (by omega)
        omega
      simp only [if_neg hnot]
      apply ih (i + 1) res
      intro k hik hkn
      exact hno k (by omega) (by omega)

theorem scanFrom_matched_le (value : Nat) (thresholds : Nat → Nat)
    (n i k res : Nat) (hik : i ≤ k) (hkn : k < i + n)
    (hth : thresholds k ≤ value) :
    k + 1 ≤ scanFrom value thresholds n i res := by
  induction n generalizing i res with
  | zero => omega
  | succ n ih =>
      rw [scanFrom]
      by_cases hcond : thresholds i ≤ value
      · simp only [if_pos hcond]
        by_cases hki : k = i
        · rw [hki]
          have hge := scanFrom_ge_initial value thresholds n (i + 1) (i + 1) (Nat.le_refl (i + 1))
          omega
        · exact ih (i + 1) (i + 1) (by omega) (by omega)
      · simp only [if_neg hcond]
        have hne : k ≠ i := by
          intro h'
          subst h'
          exact hcond hth
        exact ih (i + 1) res (by omega) (by omega)

theorem scanFrom_exists_matched_source (value : Nat) (thresholds : Nat → Nat)
    (n i res : Nat)
    (hex : ∃ k, i ≤ k ∧ k < i + n ∧ thresholds k ≤ value) :
    ∃ k, i ≤ k ∧ k < i + n ∧ thresholds k ≤ value ∧
      scanFrom value thresholds n i res = k + 1 := by
  induction n generalizing i res with
  | zero =>
      rcases hex with ⟨k, _, hlt, _⟩
      omega
  | succ n ih =>
      rw [scanFrom]
      by_cases hcond : thresholds i ≤ value
      · simp only [if_pos hcond]
        by_cases hexn : ∃ k, i + 1 ≤ k ∧ k < i + 1 + n ∧ thresholds k ≤ value
        · rcases ih (i + 1) (i + 1) hexn with ⟨k, h1, h2, h3, heq⟩
          exact ⟨k, by omega, by omega, h3, heq⟩
        · have hno : ∀ k, i + 1 ≤ k → k < i + 1 + n → value < thresholds k := by
            intro k h1 h2
            by_cases hle : thresholds k ≤ value
            · exact False.elim (hexn ⟨k, h1, h2, hle⟩)
            · omega
          have heq := scanFrom_eq_res_of_no_match value thresholds n (i + 1) (i + 1) hno
          exact ⟨i, by omega, by omega, hcond, by omega⟩
      · simp only [if_neg hcond]
        rcases hex with ⟨k, h1, h2, h3⟩
        have hne : k ≠ i := by
          intro h'
          subst h'
          exact hcond h3
        have hik : i + 1 ≤ k := by omega
        rcases ih (i + 1) res ⟨k, hik, by omega, h3⟩ with ⟨j, h4, h5, h6, heq⟩
        exact ⟨j, by omega, by omega, h6, heq⟩

theorem scanFrom_eq_res_or_matched (value : Nat) (thresholds : Nat → Nat)
    (n i res : Nat) :
    scanFrom value thresholds n i res = res ∨
      ∃ k, i ≤ k ∧ k < i + n ∧ thresholds k ≤ value ∧
        scanFrom value thresholds n i res = k + 1 := by
  by_cases hex : ∃ k, i ≤ k ∧ k < i + n ∧ thresholds k ≤ value
  · exact Or.inr (scanFrom_exists_matched_source value thresholds n i res hex)
  · apply Or.inl
    apply scanFrom_eq_res_of_no_match
    intro k h1 h2
    by_cases hle : thresholds k ≤ value
    · exact False.elim (hex ⟨k, h1, h2, hle⟩)
    · omega

theorem scanFrom_mono_value (thresholds : Nat → Nat) (value₁ value₂ : Nat)
    (hval : value₁ ≤ value₂) (n i r₁ r₂ : Nat) (hr₁ : r₁ ≤ i) (hr₂ : r₂ ≤ i)
    (hr : r₁ ≤ r₂) :
    scanFrom value₁ thresholds n i r₁ ≤ scanFrom value₂ thresholds n i r₂ := by
  induction n generalizing i r₁ r₂ with
  | zero => simpa [scanFrom] using hr
  | succ n ih =>
      rw [scanFrom, scanFrom]
      by_cases h1 : thresholds i ≤ value₁
      · have h2 : thresholds i ≤ value₂ := by omega
        simp only [if_pos h1, if_pos h2]
        exact ih (i + 1) (i + 1) (i + 1) (by omega) (by omega) (Nat.le_refl _)
      · by_cases h2 : thresholds i ≤ value₂
        · simp only [if_neg h1, if_pos h2]
          exact ih (i + 1) r₁ (i + 1) (by omega) (by omega) (by omega)
        · simp only [if_neg h1, if_neg h2]
          exact ih (i + 1) r₁ r₂ (by omega) (by omega) hr

theorem levelForExperience_bounds (thresholds : Nat → Nat)
    (totalExp fallback capLevel : Nat) (hcap : 1 ≤ capLevel) :
    1 ≤ levelForExperience totalExp fallback capLevel thresholds ∧
      levelForExperience totalExp fallback capLevel thresholds ≤ capLevel := by
  unfold levelForExperience
  dsimp only
  have hcl := clampLevel_spec fallback capLevel hcap
  constructor
  · apply scanFrom_ge_one
    exact hcl.1
  · have h := scanFrom_le (Nat.min totalExp (maximumAllowedExperience capLevel thresholds))
      thresholds capLevel 0 (clampLevel fallback capLevel) (by simpa using hcl.2.1)
    simpa using h

theorem levelForExperience_spec (thresholds : Nat → Nat)
    (hzero : thresholds 0 = 0) (totalExp fallback capLevel : Nat)
    (hcap : 1 ≤ capLevel) :
    let value := Nat.min totalExp (maximumAllowedExperience capLevel thresholds)
    let l := levelForExperience totalExp fallback capLevel thresholds
    1 ≤ l ∧ l ≤ capLevel ∧ thresholds (l - 1) ≤ value ∧
      (∀ k, l < k → k ≤ capLevel → value < thresholds (k - 1)) := by
  intro value l
  have hbound : 1 ≤ l ∧ l ≤ capLevel :=
    levelForExperience_bounds thresholds totalExp fallback capLevel hcap
  have hex : ∃ k, 0 ≤ k ∧ k < 0 + capLevel ∧ thresholds k ≤ value := by
    refine ⟨0, Nat.le_refl 0, by omega, ?_⟩
    simp [value, hzero]
  have hl_def : l = scanFrom value thresholds capLevel 0 (clampLevel fallback capLevel) := rfl
  have hsrc := scanFrom_exists_matched_source value thresholds capLevel 0
    (clampLevel fallback capLevel) hex
  rcases hsrc with ⟨k, hk0, hkcap, hth, heq⟩
  have hl : l = k + 1 := by rw [hl_def]; exact heq
  refine ⟨hbound.1, hbound.2, ?_, ?_⟩
  · have hk : l - 1 = k := by omega
    rw [hk]
    exact hth
  · intro k' hlk hkcap'
    by_cases hth' : thresholds (k' - 1) ≤ value
    · have hle := scanFrom_matched_le value thresholds capLevel 0 (k' - 1)
        (clampLevel fallback capLevel) (by omega) (by omega) hth'
      have hk' : k' = (k' - 1) + 1 := by omega
      rw [hk'] at hle
      omega
    · omega

theorem levelForExperience_cap_clamp (thresholds : Nat → Nat)
    (hzero : thresholds 0 = 0) (totalExp fallback capLevel : Nat)
    (hcap : 1 ≤ capLevel)
    (hvalue : thresholds (capLevel - 1) ≤
      Nat.min totalExp (maximumAllowedExperience capLevel thresholds)) :
    levelForExperience totalExp fallback capLevel thresholds = capLevel := by
  have hbound := levelForExperience_bounds thresholds totalExp fallback capLevel hcap
  unfold levelForExperience
  dsimp only
  have hle := scanFrom_matched_le
    (Nat.min totalExp (maximumAllowedExperience capLevel thresholds)) thresholds
    capLevel 0 (capLevel - 1) (clampLevel fallback capLevel) (by omega) (by omega) hvalue
  have hcap' : (capLevel - 1) + 1 = capLevel := by omega
  rw [hcap'] at hle
  have hbound' := hbound.2
  unfold levelForExperience at hbound'
  dsimp only at hbound'
  omega

theorem levelForExperience_monotone (thresholds : Nat → Nat)
    (hzero : thresholds 0 = 0) (total₁ total₂ fallback₁ fallback₂ capLevel : Nat)
    (hle : total₁ ≤ total₂) :
    levelForExperience total₁ fallback₁ capLevel thresholds ≤
      levelForExperience total₂ fallback₂ capLevel thresholds := by
  unfold levelForExperience
  dsimp only
  have hv : Nat.min total₁ (maximumAllowedExperience capLevel thresholds) ≤
      Nat.min total₂ (maximumAllowedExperience capLevel thresholds) := by
    simp only [Nat.min_def]
    split <;> split <;> omega
  cases capLevel with
  | zero =>
      simp only [scanFrom]
      unfold clampLevel
      simp only [Nat.min_def, Nat.max_def]
      repeat' split
      all_goals omega
  | succ n =>
      rw [scanFrom, scanFrom]
      have h0 : thresholds 0 ≤
          Nat.min total₁ (maximumAllowedExperience (n + 1) thresholds) := by
        simp [hzero]
      have h0' : thresholds 0 ≤
          Nat.min total₂ (maximumAllowedExperience (n + 1) thresholds) := by
        simp [hzero]
      simp only [if_pos h0, if_pos h0']
      exact scanFrom_mono_value thresholds _ _ hv n 1 1 1 (Nat.le_refl 1) (Nat.le_refl 1) (Nat.le_refl 1)

-- ## Staged-progression over-cap overlay (`progression.overcap_policy`)

theorem overcapAward_totalExp_eq (currentLevel currentExp requestedExp capLevel : Nat)
    (thresholds : Nat → Nat) :
    (overcapAward currentLevel currentExp requestedExp capLevel thresholds).totalExp =
      Nat.max currentExp
        (applyAward currentExp requestedExp
          (maximumAllowedExperience capLevel thresholds)).totalExp := rfl

theorem overcapAward_level_eq (currentLevel currentExp requestedExp capLevel : Nat)
    (thresholds : Nat → Nat) :
    (overcapAward currentLevel currentExp requestedExp capLevel thresholds).level =
      Nat.max currentLevel
        (levelForExperience
          (applyAward currentExp requestedExp
            (maximumAllowedExperience capLevel thresholds)).totalExp
          currentLevel capLevel thresholds) := rfl

theorem overcapAward_totalExp_ge_current (currentLevel currentExp requestedExp
    capLevel : Nat) (thresholds : Nat → Nat) :
    currentExp ≤
      (overcapAward currentLevel currentExp requestedExp capLevel thresholds).totalExp :=
  Nat.le_max_left _ _

theorem overcapAward_totalExp_ge_award (currentLevel currentExp requestedExp
    capLevel : Nat) (thresholds : Nat → Nat) :
    (applyAward currentExp requestedExp
        (maximumAllowedExperience capLevel thresholds)).totalExp ≤
      (overcapAward currentLevel currentExp requestedExp capLevel thresholds).totalExp :=
  Nat.le_max_right _ _

theorem overcapAward_level_ge_current (currentLevel currentExp requestedExp
    capLevel : Nat) (thresholds : Nat → Nat) :
    currentLevel ≤
      (overcapAward currentLevel currentExp requestedExp capLevel thresholds).level :=
  Nat.le_max_left _ _

theorem overcapAward_level_ge_resolved (currentLevel currentExp requestedExp
    capLevel : Nat) (thresholds : Nat → Nat) :
    (levelForExperience
        (applyAward currentExp requestedExp
          (maximumAllowedExperience capLevel thresholds)).totalExp
        currentLevel capLevel thresholds) ≤
      (overcapAward currentLevel currentExp requestedExp capLevel thresholds).level :=
  Nat.le_max_right _ _

theorem overcapAward_conservation (currentLevel currentExp requestedExp capLevel : Nat)
    (thresholds : Nat → Nat) :
    (overcapAward currentLevel currentExp requestedExp capLevel thresholds).acceptedExp +
      (overcapAward currentLevel currentExp requestedExp capLevel thresholds).discardedExp =
        requestedExp :=
  applyAward_conservation _ _ _

/-- With a zero request the overlay leaves `totalExp` untouched (it can never
decrease an existing total, even above the cap). -/
theorem overcapAward_zero_request (currentLevel currentExp capLevel : Nat)
    (thresholds : Nat → Nat) :
    (overcapAward currentLevel currentExp 0 capLevel thresholds).totalExp = currentExp := by
  unfold overcapAward
  dsimp only
  have h : (applyAward currentExp 0
      (maximumAllowedExperience capLevel thresholds)).totalExp ≤ currentExp := by
    rw [applyAward_total_eq_min]; exact Nat.min_le_left _ _
  exact Nat.max_eq_left h

/-- When the current EXP is at or below the cap bound, the overlay accepts the
same clamped total as the ordinary award. -/
theorem overcapAward_totalExp_eq_award_of_le (currentLevel currentExp requestedExp
    capLevel : Nat) (thresholds : Nat → Nat)
    (h : currentExp ≤ maximumAllowedExperience capLevel thresholds) :
    (overcapAward currentLevel currentExp requestedExp capLevel thresholds).totalExp =
      (applyAward currentExp requestedExp
        (maximumAllowedExperience capLevel thresholds)).totalExp := by
  unfold overcapAward
  dsimp only
  have hle : currentExp ≤ (applyAward currentExp requestedExp
      (maximumAllowedExperience capLevel thresholds)).totalExp := by
    rw [applyAward_total_eq_min]
    have h1 : currentExp ≤ currentExp + requestedExp := Nat.le_add_right _ _
    exact Nat.le_min.mpr ⟨h1, h⟩
  exact Nat.max_eq_right hle

/-- For an over-cap character the native overlay keeps the existing level; the
pre-cutover JS kill reference resolves through `levelForExperience` and lowers
it to at most the effective cap. -/
theorem overcapAward_preserves_over_cap_level {currentLevel currentExp requestedExp
    capLevel : Nat} (thresholds : Nat → Nat) (hcap : 1 ≤ capLevel)
    (hover : capLevel ≤ currentLevel) :
    (overcapAward currentLevel currentExp requestedExp capLevel thresholds).level =
      currentLevel ∧
    (jsKillAward currentLevel currentExp requestedExp capLevel thresholds).level ≤
      capLevel := by
  constructor
  · unfold overcapAward
    dsimp only
    have hres : levelForExperience
        (applyAward currentExp requestedExp
          (maximumAllowedExperience capLevel thresholds)).totalExp
        currentLevel capLevel thresholds ≤ capLevel :=
      (levelForExperience_bounds thresholds _ currentLevel capLevel hcap).2
    have hle : levelForExperience
        (applyAward currentExp requestedExp
          (maximumAllowedExperience capLevel thresholds)).totalExp
        currentLevel capLevel thresholds ≤ currentLevel := by omega
    exact Nat.max_eq_left hle
  · unfold jsKillAward
    dsimp only
    exact (levelForExperience_bounds thresholds _ currentLevel capLevel hcap).2

/-- The overlay never lowers EXP below the clamped award; the JS quest
reference clamps EXP but keeps the existing level. -/
theorem overcapAward_js_reference_comparison (currentLevel currentExp requestedExp
    capLevel : Nat) (thresholds : Nat → Nat) :
    (jsQuestAward currentLevel currentExp requestedExp capLevel thresholds).level =
      currentLevel ∧
    (jsQuestAward currentLevel currentExp requestedExp capLevel thresholds).totalExp =
      (applyAward currentExp requestedExp
        (maximumAllowedExperience capLevel thresholds)).totalExp ∧
    (jsKillAward currentLevel currentExp requestedExp capLevel thresholds).totalExp =
      (applyAward currentExp requestedExp
        (maximumAllowedExperience capLevel thresholds)).totalExp := by
  exact ⟨rfl, rfl, rfl⟩

/-- Native over-cap preservation: when the existing total is already above the
clamped award, the overlay keeps the existing total instead of lowering it. -/
theorem overcapAward_preserves_over_cap_exp (currentLevel currentExp requestedExp
    capLevel : Nat) (thresholds : Nat → Nat)
    (h : (applyAward currentExp requestedExp
        (maximumAllowedExperience capLevel thresholds)).totalExp ≤ currentExp) :
    (overcapAward currentLevel currentExp requestedExp capLevel thresholds).totalExp =
      currentExp := by
  unfold overcapAward
  dsimp only
  exact Nat.max_eq_left h

end C4Spec.Proofs.Progression
