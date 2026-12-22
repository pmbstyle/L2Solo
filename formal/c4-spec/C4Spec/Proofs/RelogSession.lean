import C4Spec.RelogSession

/-! Clean-room proofs for the Clan Hall functions & lease FSM and the relogin
    session persistence contract FSM (including a dirty-disconnect negative
    control). Every theorem is audited in `C4Spec/CheckAxioms.lean`. -/

namespace C4Spec.Proofs.RelogSession

open C4Spec.Siege C4Spec.RelogSession

/-! ### Clan Hall lease & function FSM invariants -/

theorem hallLeaseStep_preserves_wellFormed (st st' : HallLeaseState)
    (act : HallLeaseAction) (hWf : st.wellFormed)
    (hStep : hallLeaseStep st act = some st') :
    st'.wellFormed := by
  rcases hWf with ⟨hActive, hTier⟩
  cases act with
  | activateFunction kind level =>
    unfold hallLeaseStep at hStep
    dsimp only at hStep
    split at hStep
    · injection hStep with hEq
      subst hEq
      rename_i hCond
      simp only [Bool.and_eq_true, decide_eq_true_eq] at hCond
      constructor
      · intro f _
        exact ⟨hCond.1.1, hCond.1.2⟩
      · intro f hMem
        simp only [List.mem_append, List.mem_singleton] at hMem
        cases hMem with
        | inl hOld =>
          have hSub : f ∈ st.activeFunctions := (List.mem_filter.mp hOld).1
          exact hTier f hSub
        | inr hNew =>
          subst hNew
          exact hCond.2
    · cases hStep
  | deactivateFunction kind =>
    unfold hallLeaseStep at hStep
    injection hStep with hEq
    subst hEq
    constructor
    · intro f hMem
      exact hActive f (List.mem_filter.mp hMem).1
    · intro f hMem
      exact hTier f (List.mem_filter.mp hMem).1
  | renewLease fee duration =>
    unfold hallLeaseStep at hStep
    dsimp only at hStep
    split at hStep
    · injection hStep with hEq
      subst hEq
      rename_i hCond
      have hDur : 0 < duration := (of_decide_eq_true hCond).2
      constructor
      · intro f hMem
        have hOld := hActive f hMem
        constructor
        · rfl
        · by_cases hBase : st.leasePaid && decide (st.now < st.leaseExpiresAt)
          · simp only [hBase, ↓reduceIte]
            have hExp : st.now < st.leaseExpiresAt := hOld.2
            omega
          · simp only [hBase, Bool.false_eq_true, ↓reduceIte]
            omega
      · exact hTier
    · cases hStep
  | expireLease =>
    unfold hallLeaseStep at hStep
    dsimp only at hStep
    split at hStep
    · injection hStep with hEq
      subst hEq
      simp [HallLeaseState.wellFormed]
    · cases hStep
  | advanceTime dt =>
    unfold hallLeaseStep at hStep
    dsimp only at hStep
    split at hStep
    · injection hStep with hEq
      subst hEq
      simp [HallLeaseState.wellFormed]
    · injection hStep with hEq
      subst hEq
      rename_i hNotExp
      constructor
      · intro f hMem
        exact ⟨(hActive f hMem).1, Nat.lt_of_not_ge hNotExp⟩
      · exact hTier

theorem hallLeaseStep_renew_deducts_fee (st st' : HallLeaseState)
    (fee duration : Nat)
    (hStep : hallLeaseStep st (.renewLease fee duration) = some st') :
    st'.treasury + fee = st.treasury ∧
      st'.treasury ≤ st.treasury ∧
      st'.leasePaid = true ∧
      st'.now < st'.leaseExpiresAt := by
  unfold hallLeaseStep at hStep
  dsimp only at hStep
  split at hStep
  · injection hStep with hEq
    subst hEq
    rename_i hCond
    have ⟨hFee, hDur⟩ := of_decide_eq_true hCond
    refine ⟨by dsimp only; omega, by dsimp only; omega, rfl, ?_⟩
    by_cases hBase : st.leasePaid && decide (st.now < st.leaseExpiresAt)
    · simp only [hBase, ↓reduceIte]
      have hLt : st.now < st.leaseExpiresAt :=
        of_decide_eq_true ((Bool.and_eq_true _ _).mp hBase).2
      omega
    · simp only [hBase, Bool.false_eq_true, ↓reduceIte]
      omega
  · cases hStep

theorem hallLeaseStep_expire_deactivates_all (st st' : HallLeaseState)
    (hStep : hallLeaseStep st .expireLease = some st') :
    st'.leasePaid = false ∧ st'.activeFunctions = [] := by
  unfold hallLeaseStep at hStep
  dsimp only at hStep
  split at hStep
  · injection hStep with hEq
    subst hEq
    exact ⟨rfl, rfl⟩
  · cases hStep

theorem hallLeaseStep_activate_requires_paid_unexpired (st st' : HallLeaseState)
    (kind : HallFunctionKind) (level : Nat)
    (hStep : hallLeaseStep st (.activateFunction kind level) = some st') :
    st.leasePaid = true ∧ st.now < st.leaseExpiresAt ∧
      level ∈ hallAllowedLevels kind st.grade := by
  unfold hallLeaseStep at hStep
  dsimp only at hStep
  split at hStep
  · rename_i hCond
    simp only [Bool.and_eq_true, decide_eq_true_eq] at hCond
    have hValid := hCond.2
    unfold fnTierValid at hValid
    simp only [Bool.and_eq_true, decide_eq_true_eq] at hValid
    have hMem : level ∈ hallAllowedLevels kind st.grade :=
      List.contains_iff_mem.mp hValid.1.2
    exact ⟨hCond.1.1, hCond.1.2, hMem⟩
  · cases hStep

/-! ### Clan Hall concrete transition lemmas -/

def sampleHallInit : HallLeaseState :=
  { grade := 1, treasury := 100000, now := 100,
    leasePaid := false, leaseExpiresAt := 100, activeFunctions := [] }

theorem sample_hall_renew_activate_expire :
    let s1 := (hallLeaseStep sampleHallInit (.renewLease 25000 500)).getD sampleHallInit
    let s2 := (hallLeaseStep s1 (.activateFunction .hp 100)).getD s1
    let s3 := (hallLeaseStep s2 (.advanceTime 500)).getD s2
    s1.treasury = 75000 ∧ s1.leasePaid = true ∧ s1.leaseExpiresAt = 600 ∧
      s2.activeFunctions = [{ kind := .hp, level := 100 }] ∧
      s3.leasePaid = false ∧ s3.activeFunctions = [] := by
  decide

theorem sample_hall_activate_unpaid_rejected :
    hallLeaseStep sampleHallInit (.activateFunction .hp 100) = none := by
  decide

theorem sample_hall_activate_bad_tier_rejected :
    let s1 := (hallLeaseStep sampleHallInit (.renewLease 25000 500)).getD sampleHallInit
    hallLeaseStep s1 (.activateFunction .hp 300) = none := by
  decide

theorem sample_hall_renew_insufficient_treasury_rejected :
    hallLeaseStep sampleHallInit (.renewLease 100001 500) = none := by
  decide

/-! ### Relogin persistence contract FSM invariants -/

theorem clampSnapshotVitals_bounded (s : SessionSnapshot) :
    (clampSnapshotVitals s).vitalsBounded := by
  unfold clampSnapshotVitals SessionSnapshot.vitalsBounded
  exact ⟨Nat.min_le_right _ _, Nat.min_le_right _ _, Nat.min_le_right _ _⟩

theorem relogStep_preserves_wellFormed (st st' : RelogState)
    (act : RelogAction) (hWf : st.wellFormed)
    (hStep : relogStep st act = some st') :
    st'.wellFormed := by
  rcases hWf with ⟨hOnline, hLiveBd, hPersBd, hCleanEq⟩
  cases act with
  | enterWorld initial =>
    unfold relogStep at hStep
    cases hPh : st.phase <;> cases hPe : st.persisted <;>
      simp [hPh, hPe] at hStep
    subst hStep
    refine ⟨by simp, ?_, ?_, by simp⟩
    · intro s hS; injection hS with hEq; subst hEq; exact clampSnapshotVitals_bounded initial
    · intro s hS; injection hS with hEq; subst hEq; exact clampSnapshotVitals_bounded initial
  | mutateSession updated =>
    unfold relogStep at hStep
    cases hPh : st.phase <;> cases hLv : st.live <;>
      simp [hPh, hLv] at hStep
    subst hStep
    refine ⟨by simp, ?_, hPersBd, by intro _ hD; cases hD⟩
    intro s hS
    injection hS with hEq
    subst hEq
    exact clampSnapshotVitals_bounded updated
  | cleanLogout =>
    unfold relogStep at hStep
    cases hPh : st.phase <;> cases hLv : st.live <;>
      simp [hPh, hLv] at hStep
    subst hStep
    refine ⟨by simp, by simp, ?_, by simp⟩
    intro s hS
    injection hS with hEq
    subst hEq
    exact hLiveBd _ hLv
  | dirtyDisconnect =>
    unfold relogStep at hStep
    cases hPh : st.phase <;> simp [hPh] at hStep
    subst hStep
    exact ⟨by simp, by simp, hPersBd, by simp⟩
  | reEnterWorld =>
    unfold relogStep at hStep
    cases hPh : st.phase <;> cases hPe : st.persisted <;>
      simp [hPh, hPe] at hStep
    subst hStep
    refine ⟨by simp, ?_, ?_, by simp⟩
    · intro s hS; injection hS with hEq; subst hEq; exact hPersBd _ hPe
    · intro s hS; injection hS with hEq; subst hEq; exact hPersBd _ hPe

theorem cleanLogout_reEnter_roundtrip (st stOff stBack : RelogState) (snap : SessionSnapshot)
    (hLive : st.live = some snap)
    (hOut : relogStep st .cleanLogout = some stOff)
    (hIn : relogStep stOff .reEnterWorld = some stBack) :
    stBack.phase = .inWorld ∧
      stBack.live = some snap ∧
      stBack.persisted = some snap ∧
      stBack.dirty = false := by
  unfold relogStep at hOut
  cases hPh : st.phase <;> simp [hPh, hLive] at hOut
  subst hOut
  unfold relogStep at hIn
  simp at hIn
  subst hIn
  exact ⟨rfl, rfl, rfl, rfl⟩

theorem cleanLogout_reEnter_preserves_fields (st stOff stBack : RelogState)
    (snap snapBack : SessionSnapshot)
    (hLive : st.live = some snap)
    (hOut : relogStep st .cleanLogout = some stOff)
    (hIn : relogStep stOff .reEnterWorld = some stBack)
    (hBack : stBack.live = some snapBack) :
    snapBack.coords = snap.coords ∧
      snapBack.hp = snap.hp ∧ snapBack.mp = snap.mp ∧ snapBack.cp = snap.cp ∧
      snapBack.effects = snap.effects ∧
      snapBack.cooldowns = snap.cooldowns ∧
      snapBack.quests = snap.quests ∧
      snapBack.macros = snap.macros ∧
      snapBack.shortcuts = snap.shortcuts := by
  have hEq := (cleanLogout_reEnter_roundtrip st stOff stBack snap hLive hOut hIn).2.1
  rw [hBack] at hEq
  injection hEq with hSnap
  subst hSnap
  exact ⟨rfl, rfl, rfl, rfl, rfl, rfl, rfl, rfl, rfl⟩

theorem dirtyDisconnect_reEnter_loses_unflushed (st stOff stBack : RelogState)
    (liveSnap persistedSnap : SessionSnapshot)
    (hLive : st.live = some liveSnap)
    (hPers : st.persisted = some persistedSnap)
    (hDiff : liveSnap ≠ persistedSnap)
    (hOut : relogStep st .dirtyDisconnect = some stOff)
    (hIn : relogStep stOff .reEnterWorld = some stBack) :
    st.live = some liveSnap ∧
      stBack.live = some persistedSnap ∧
      stBack.live ≠ some liveSnap := by
  unfold relogStep at hOut
  cases hPh : st.phase <;> simp [hPh] at hOut
  subst hOut
  unfold relogStep at hIn
  simp [hPers] at hIn
  subst hIn
  refine ⟨hLive, rfl, ?_⟩
  intro hEq
  injection hEq with hS
  exact hDiff hS.symm

/-! ### Relogin concrete positive and negative-control lemmas -/

def sampleSnapInit : SessionSnapshot :=
  { coords := { x := 82698, y := 148638, z := -3473 },
    hp := 1200, maxHp := 1500, mp := 400, maxMp := 600, cp := 500, maxCp := 500,
    effects := [{ skillId := 1068, level := 3, remainingMs := 1200000, isDot := false }],
    cooldowns := [{ skillId := 3, remainingMs := 5000 }],
    quests := [{ questId := 635, cond := 1, completed := false }],
    macros := [{ macroId := 1, slotCount := 3 }],
    shortcuts := [{ page := 0, slot := 0, kind := 2, targetId := 3 }] }

def sampleSnapMutated : SessionSnapshot :=
  { coords := { x := 83100, y := 149200, z := -3400 },
    hp := 950, maxHp := 1500, mp := 280, maxMp := 600, cp := 320, maxCp := 500,
    effects := [
      { skillId := 1068, level := 3, remainingMs := 1150000, isDot := false },
      { skillId := 1168, level := 7, remainingMs := 15000, isDot := true }],
    cooldowns := [{ skillId := 3, remainingMs := 2000 }, { skillId := 1168, remainingMs := 8000 }],
    quests := [{ questId := 635, cond := 2, completed := true }],
    macros := [{ macroId := 1, slotCount := 3 }, { macroId := 2, slotCount := 1 }],
    shortcuts := [
      { page := 0, slot := 0, kind := 2, targetId := 3 },
      { page := 0, slot := 1, kind := 2, targetId := 1168 }] }

def sampleRelogOffline : RelogState :=
  { phase := .offline, live := none, persisted := none, dirty := false }

theorem sample_clean_relog_roundtrip_exact :
    let s1 := (relogStep sampleRelogOffline (.enterWorld sampleSnapInit)).getD sampleRelogOffline
    let s2 := (relogStep s1 (.mutateSession sampleSnapMutated)).getD s1
    let s3 := (relogStep s2 .cleanLogout).getD s2
    let s4 := (relogStep s3 .reEnterWorld).getD s3
    s4.phase = .inWorld ∧ s4.dirty = false ∧ s4.live = some sampleSnapMutated := by
  decide

theorem sample_dirty_disconnect_negative_control :
    let s1 := (relogStep sampleRelogOffline (.enterWorld sampleSnapInit)).getD sampleRelogOffline
    let s2 := (relogStep s1 (.mutateSession sampleSnapMutated)).getD s1
    let s3 := (relogStep s2 .dirtyDisconnect).getD s2
    let s4 := (relogStep s3 .reEnterWorld).getD s3
    s2.dirty = true ∧
      s4.live = some sampleSnapInit ∧
      s4.live ≠ some sampleSnapMutated := by
  decide

end C4Spec.Proofs.RelogSession
