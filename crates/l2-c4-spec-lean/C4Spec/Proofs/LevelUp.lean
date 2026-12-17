import C4Spec.LevelUp

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.LevelUp

open C4Spec.LevelUp

theorem selectSkillLevel_nil (target : Nat) : selectSkillLevel [] target = none := rfl

theorem selectSkillLevel_none_no_eligible {entries : List TreeLevel} {target : Nat}
    (h : selectSkillLevel entries target = none) {lv p : Nat}
    (hmem : (lv, p) ∈ entries) : ¬ p ≤ target := by
  induction entries with
  | nil => simp at hmem
  | cons e es ih =>
      rcases e with ⟨lv0, p0⟩
      simp only [selectSkillLevel] at h
      cases hacc : selectSkillLevel es target with
      | none =>
          by_cases hp0 : p0 ≤ target
          · simp [hacc, hp0] at h
          · rcases List.mem_cons.mp hmem with heq | hmem'
            · injection heq with h1 h2; subst h2; exact hp0
            · exact ih hacc hmem'
      | some best =>
          by_cases hp0 : p0 ≤ target <;> simp [hacc, hp0] at h

theorem selectSkillLevel_mem {entries : List TreeLevel} {target : Nat} :
    ∀ {v : Nat}, selectSkillLevel entries target = some v →
      ∃ p, (v, p) ∈ entries ∧ p ≤ target := by
  induction entries with
  | nil =>
      intro v h
      simp [selectSkillLevel] at h
  | cons e es ih =>
      rcases e with ⟨lv0, p0⟩
      intro v h
      simp only [selectSkillLevel] at h
      cases hacc : selectSkillLevel es target with
      | none =>
          by_cases hp0 : p0 ≤ target
          · simp [hacc, hp0] at h
            exact ⟨p0, by simp [h], hp0⟩
          · simp [hacc, hp0] at h
      | some best =>
          by_cases hp0 : p0 ≤ target
          · simp [hacc, hp0] at h
            by_cases hle : lv0 ≤ best
            · have hv : v = best := by
                have hmax : max lv0 best = best := Nat.max_eq_right hle
                omega
              obtain ⟨p, hmem, hp⟩ := ih hacc
              exact ⟨p, by simp [hv, hmem], hp⟩
            · have hv : v = lv0 := by
                have hmax : max lv0 best = lv0 := Nat.max_eq_left (by omega)
                omega
              exact ⟨p0, by simp [hv], hp0⟩
          · simp [hacc, hp0] at h
            subst h
            obtain ⟨p, hmem, hp⟩ := ih hacc
            exact ⟨p, by simp [hmem], hp⟩

theorem selectSkillLevel_bound {entries : List TreeLevel} {target : Nat} :
    ∀ {v : Nat}, selectSkillLevel entries target = some v →
      ∀ {lv p : Nat}, (lv, p) ∈ entries → p ≤ target → lv ≤ v := by
  induction entries with
  | nil =>
      intro v h
      simp [selectSkillLevel] at h
  | cons e es ih =>
      rcases e with ⟨lv0, p0⟩
      intro v h lv p hmem hp
      simp only [selectSkillLevel] at h
      cases hacc : selectSkillLevel es target with
      | none =>
          by_cases hp0 : p0 ≤ target
          · simp [hacc, hp0] at h
            rw [← h]
            rcases List.mem_cons.mp hmem with heq | hmem'
            · injection heq with h1 h2; subst h1; omega
            · exact absurd hp (selectSkillLevel_none_no_eligible hacc hmem')
          · simp [hacc, hp0] at h
      | some best =>
          by_cases hp0 : p0 ≤ target
          · simp [hacc, hp0] at h
            rw [← h]
            rcases List.mem_cons.mp hmem with heq | hmem'
            · injection heq with h1 h2; subst h1; omega
            · have := ih hacc hmem' hp; omega
          · simp [hacc, hp0] at h
            rcases List.mem_cons.mp hmem with heq | hmem'
            · injection heq with h1 h2; subst h1; omega
            · have hle := ih hacc hmem' hp
              omega

theorem selectSkillLevel_some_iff {entries : List TreeLevel} {target : Nat} :
    (∃ v, selectSkillLevel entries target = some v) ↔
      ∃ lv p, (lv, p) ∈ entries ∧ p ≤ target := by
  constructor
  · rintro ⟨v, h⟩
    obtain ⟨p, hmem, hp⟩ := selectSkillLevel_mem h
    exact ⟨v, p, hmem, hp⟩
  · rintro ⟨lv, p, hmem, hp⟩
    induction entries with
    | nil => simp at hmem
    | cons e es ih =>
        rcases e with ⟨lv0, p0⟩
        simp only [selectSkillLevel]
        cases hacc : selectSkillLevel es target with
        | none =>
            by_cases hp0 : p0 ≤ target
            · exact ⟨lv0, by simp [hacc, hp0]⟩
            · rcases List.mem_cons.mp hmem with heq | hmem'
              · injection heq with h1 h2; subst h1; omega
              · have hex : ∃ v, selectSkillLevel es target = some v := ih hmem'
                obtain ⟨v, hv⟩ := hex
                simp [hacc] at hv
        | some best =>
            by_cases hp0 : p0 ≤ target
            · exact ⟨max lv0 best, by simp [hacc, hp0]⟩
            · rcases List.mem_cons.mp hmem with heq | hmem'
              · injection heq with h1 h2; subst h1; omega
              · exact ⟨best, by simp [hacc, hp0]⟩

theorem resolveSkillLevel_mem {defined : List Nat} {requested v : Nat}
    (h : resolveSkillLevel defined requested = some v) : v ∈ defined ∧ v ≤ requested := by
  unfold resolveSkillLevel at h
  obtain ⟨p, hmem, hp⟩ := selectSkillLevel_mem h
  have hmem' : (v, p) ∈ defined.map (fun lv => (lv, lv)) := hmem
  rcases List.mem_map.mp hmem' with ⟨lv, hlv, heq⟩
  injection heq with h1 h2
  subst h1; subst h2
  exact ⟨hlv, hp⟩

theorem resolveSkillLevel_bound {defined : List Nat} {requested v : Nat}
    (h : resolveSkillLevel defined requested = some v) {lv : Nat}
    (hmem : lv ∈ defined) (hlv : lv ≤ requested) : lv ≤ v := by
  unfold resolveSkillLevel at h
  have hmem' : (lv, lv) ∈ defined.map (fun l => (l, l)) := by
    exact List.mem_map.mpr ⟨lv, hmem, rfl⟩
  exact selectSkillLevel_bound h hmem' hlv

theorem resolveSkillLevel_some_iff {defined : List Nat} {requested : Nat} :
    (∃ v, resolveSkillLevel defined requested = some v) ↔
      ∃ lv ∈ defined, lv ≤ requested := by
  unfold resolveSkillLevel
  rw [selectSkillLevel_some_iff]
  constructor
  · rintro ⟨lv, p, hmem, hp⟩
    rcases List.mem_map.mp hmem with ⟨d, hd, heq⟩
    injection heq with h1 h2
    subst h1; subst h2
    exact ⟨d, hd, hp⟩
  · rintro ⟨lv, hmem, hp⟩
    exact ⟨lv, lv, List.mem_map.mpr ⟨lv, hmem, rfl⟩, hp⟩

theorem awardedSkillLevel_ge_stored (stored : Nat) (resolved : Option Nat) :
    stored ≤ awardedSkillLevel stored resolved := by
  cases resolved with
  | none => simp [awardedSkillLevel]
  | some r => exact Nat.le_max_left stored r

theorem awardedSkillLevel_ge_resolved (stored r : Nat) :
    r ≤ awardedSkillLevel stored (some r) := by
  exact Nat.le_max_right stored r

theorem awardedSkillLevel_no_downgrade {stored r : Nat} (h : r ≤ stored) :
    awardedSkillLevel stored (some r) = stored := by
  simp [awardedSkillLevel, Nat.max_eq_left h]

theorem awardedSkillLevel_none (stored : Nat) :
    awardedSkillLevel stored none = stored := rfl

theorem awardedSkillLevel_idempotent (stored r : Nat) :
    awardedSkillLevel (awardedSkillLevel stored (some r)) (some r) =
      awardedSkillLevel stored (some r) := by
  simp only [awardedSkillLevel]
  rw [Nat.max_assoc, Nat.max_eq_left (Nat.le_refl r)]

theorem awardedSkillLevel_zero_resolved (stored : Nat) :
    awardedSkillLevel stored (some 0) = stored := by
  simp [awardedSkillLevel]

theorem levelUpTarget_eq (newLevel : Nat) : levelUpTarget newLevel = newLevel := rfl

theorem awardApplies_iff (currentLevel newLevel : Nat) :
    awardApplies currentLevel newLevel = true ↔ currentLevel < newLevel := by
  unfold awardApplies
  simp

theorem awardApplies_false_of_le {currentLevel newLevel : Nat} (h : newLevel ≤ currentLevel) :
    awardApplies currentLevel newLevel = false := by
  unfold awardApplies
  simp [h]

end C4Spec.Proofs.LevelUp
