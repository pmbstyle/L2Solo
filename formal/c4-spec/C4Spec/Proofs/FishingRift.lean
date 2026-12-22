import C4Spec.FishingRift

/-! Clean-room proofs for the Fishing (resting/pulling phase matching) and
    Dimensional Rift finite state machines. Every theorem is audited in
    `C4Spec/CheckAxioms.lean`. -/

namespace C4Spec.Proofs.FishingRift

open C4Spec.FishingRift C4Spec.Events

/-! ### Fishing FSM invariants -/

theorem fishStep_terminal_none (cfg : FishConfig) (st : FishState) (act : FishAction)
    (hTerm : st.phase.isTerminal = true) :
    fishStep cfg st act = none := by
  unfold fishStep
  simp [hTerm]

theorem fishStepTotal_terminal_id (cfg : FishConfig) (st : FishState) (act : FishAction)
    (hTerm : st.phase.isTerminal = true) :
    fishStepTotal cfg st act = st := by
  unfold fishStepTotal
  rw [fishStep_terminal_none cfg st act hTerm]
  rfl

theorem applyFishAction_preserves_wellFormed (cfg : FishConfig) (st st' : FishState)
    (expected : FishStance) (dmg : Nat) (hWf : st.wellFormed cfg)
    (hAct : applyFishAction cfg st expected dmg = some st') :
    st'.wellFormed cfg := by
  rcases hWf with ⟨hHp, hWrong, hTim⟩
  unfold applyFishAction at hAct
  split at hAct
  · split at hAct
    · injection hAct with hEq
      subst hEq
      exact ⟨Nat.le_trans (Nat.sub_le _ _) hHp,
        Nat.le_trans (Nat.sub_le _ _) hWrong, hTim⟩
    · dsimp only at hAct
      split at hAct
      · injection hAct with hEq
        subst hEq
        exact ⟨Nat.min_le_left _ _, Nat.le_refl _, hTim⟩
      · injection hAct with hEq
        subst hEq
        rename_i hNotMax
        exact ⟨Nat.min_le_left _ _, Nat.le_of_lt (Nat.lt_of_not_ge hNotMax), hTim⟩
  · cases hAct

theorem fishStep_preserves_wellFormed (cfg : FishConfig) (st st' : FishState)
    (act : FishAction) (hWf : st.wellFormed cfg)
    (hStep : fishStep cfg st act = some st') :
    st'.wellFormed cfg := by
  have hWfCopy := hWf
  rcases hWf with ⟨hHp, hWrong, hTim⟩
  unfold fishStep at hStep
  by_cases hTerm : st.phase.isTerminal = true
  · simp [hTerm] at hStep
  · simp [hTerm] at hStep
    cases act with
    | startCast initHp initTimer =>
      dsimp only at hStep
      split at hStep
      · injection hStep with hEq
        subst hEq
        rename_i hCond
        rcases hCond with ⟨_, _, hHpMax, _, hTimMax⟩
        exact ⟨hHpMax, Nat.zero_le _, hTimMax⟩
      · cases hStep
    | fishBite initialStance =>
      dsimp only at hStep
      split at hStep
      · injection hStep with hEq
        subst hEq
        exact ⟨hHp, hWrong, hTim⟩
      · cases hStep
    | setFishStance stance =>
      dsimp only at hStep
      split at hStep
      · injection hStep with hEq
        subst hEq
        exact ⟨hHp, hWrong, hTim⟩
      · cases hStep
    | pump =>
      exact applyFishAction_preserves_wellFormed cfg st st' .resting cfg.pumpDmg hWfCopy hStep
    | reel =>
      exact applyFishAction_preserves_wellFormed cfg st st' .pulling cfg.reelDmg hWfCopy hStep
    | tickTimer dt =>
      dsimp only at hStep
      cases hPh : st.phase with
      | casting =>
        simp only [hPh] at hStep
        split at hStep
        · injection hStep with hEq
          subst hEq
          exact ⟨hHp, hWrong, Nat.zero_le _⟩
        · injection hStep with hEq
          subst hEq
          exact ⟨hHp, hWrong, Nat.le_trans (Nat.sub_le _ _) hTim⟩
      | fighting =>
        simp only [hPh] at hStep
        split at hStep
        · injection hStep with hEq
          subst hEq
          exact ⟨hHp, hWrong, Nat.zero_le _⟩
        · injection hStep with hEq
          subst hEq
          exact ⟨hHp, hWrong, Nat.le_trans (Nat.sub_le _ _) hTim⟩
      | idle => simp only [hPh] at hStep; cases hStep
      | won => simp only [hPh] at hStep; cases hStep
      | failed => simp only [hPh] at hStep; cases hStep
      | cancelled => simp only [hPh] at hStep; cases hStep
    | cancel =>
      dsimp only at hStep
      split at hStep
      · injection hStep with hEq
        subst hEq
        exact ⟨hHp, hWrong, Nat.zero_le _⟩
      · cases hStep
    | finish =>
      dsimp only at hStep
      split at hStep
      · split at hStep
        · injection hStep with hEq
          subst hEq
          exact ⟨hHp, hWrong, hTim⟩
        · split at hStep
          · injection hStep with hEq
            subst hEq
            exact ⟨hHp, hWrong, hTim⟩
          · cases hStep
      · cases hStep

theorem fishStep_finish_won_iff (cfg : FishConfig) (st : FishState)
    (hFight : st.phase = .fighting) :
    (∃ st', fishStep cfg st .finish = some st' ∧ st'.phase = .won) ↔
      st.fishHp = 0 ∧ 0 < st.timer ∧
        fishingCatchAllowed cfg.activity true st.inWater = true := by
  unfold fishStep
  simp only [hFight, FishPhase.isTerminal, Bool.false_eq_true, ↓reduceIte,
    Bool.and_eq_true, decide_eq_true_eq]
  constructor
  · intro ⟨st', hEq, hWon⟩
    by_cases h1 : (st.fishHp = 0 ∧ 0 < st.timer) ∧
        fishingCatchAllowed cfg.activity true st.inWater = true
    · exact ⟨h1.1.1, h1.1.2, h1.2⟩
    · simp only [h1, ↓reduceIte] at hEq
      by_cases h2 : st.timer = 0
      · simp only [h2, ↓reduceIte] at hEq
        injection hEq with hSt
        subst hSt
        cases hWon
      · simp only [h2, ↓reduceIte] at hEq
        cases hEq
  · intro ⟨hHp0, hTimPos, hCatch⟩
    exact ⟨{ st with phase := .won }, by simp [hHp0, hTimPos, hCatch], rfl⟩

theorem fishStep_timeout_fails (cfg : FishConfig) (st : FishState) (dt : Nat)
    (hFight : st.phase = .fighting) (hExp : st.timer ≤ dt) :
    ∃ st', fishStep cfg st (.tickTimer dt) = some st' ∧
      st'.phase = .failed ∧ st'.timer = 0 := by
  unfold fishStep
  simp [hFight, FishPhase.isTerminal, hExp]

theorem fishStep_wrong_phase_breaks_line (cfg : FishConfig) (st : FishState)
    (expected : FishStance) (dmg : Nat)
    (hFight : st.phase = .fighting) (hTim : 0 < st.timer) (hHp : 0 < st.fishHp)
    (hWrongStance : st.stance ≠ expected)
    (hLimit : cfg.maxWrongActions ≤ st.wrongActions + 1) :
    ∃ st', applyFishAction cfg st expected dmg = some st' ∧
      st'.phase = .failed ∧ st'.wrongActions = cfg.maxWrongActions := by
  unfold applyFishAction
  simp [hFight, hTim, hHp, hWrongStance, hLimit]

theorem fishStep_startCast_requires_castAllowed (cfg : FishConfig) (st : FishState)
    (initHp initTimer : Nat)
    (hDisallowed : fishingCastAllowed cfg.activity st.skillLevel
      st.inWater st.hasRod st.chargedShot = false) :
    fishStep cfg st (.startCast initHp initTimer) = none := by
  unfold fishStep
  by_cases hTerm : st.phase.isTerminal = true
  · simp [hTerm]
  · simp [hTerm, hDisallowed]

/-! ### Fishing concrete transition lemmas -/

def sampleFishConfig : FishConfig :=
  { activity := {
      minSkillLevel := 1,
      requiresWater := true,
      requiresRod := true,
      requiresNoChargedShot := false,
      hasCatchTable := true },
    -- Caller-supplied test abstraction (not asserted as a canonical C4 constant).
    maxHp := 100, maxTimer := 60, maxWrongActions := 3,
    pumpDmg := 40, reelDmg := 30, wrongRegen := 10 }

def sampleFishIdle : FishState :=
  { phase := .idle, stance := .resting, fishHp := 0, wrongActions := 0, timer := 0,
    skillLevel := 1, hasRod := true, inWater := true, hasLure := true, chargedShot := false }

theorem sample_fish_win_trace :
    let s1 := fishStepTotal sampleFishConfig sampleFishIdle (.startCast 60 30)
    let s2 := fishStepTotal sampleFishConfig s1 (.fishBite .resting)
    let s3 := fishStepTotal sampleFishConfig s2 .pump
    let s4 := fishStepTotal sampleFishConfig s3 (.setFishStance .pulling)
    let s5 := fishStepTotal sampleFishConfig s4 .reel
    let s6 := fishStepTotal sampleFishConfig s5 .finish
    s3.fishHp = 20 ∧ s3.wrongActions = 0 ∧
      s5.fishHp = 0 ∧ s5.wrongActions = 0 ∧
      s6.phase = .won := by
  decide

theorem sample_fish_wrong_phase_breaks_line_trace :
    let s1 := fishStepTotal sampleFishConfig sampleFishIdle (.startCast 50 30)
    let s2 := fishStepTotal sampleFishConfig s1 (.fishBite .resting)
    -- Reel while resting (wrong 1), pump while pulling (wrong 2), reel while resting (wrong 3 -> fail).
    let s3 := fishStepTotal sampleFishConfig s2 .reel
    let s4 := fishStepTotal sampleFishConfig s3 (.setFishStance .pulling)
    let s5 := fishStepTotal sampleFishConfig s4 .pump
    let s6 := fishStepTotal sampleFishConfig s5 (.setFishStance .resting)
    let s7 := fishStepTotal sampleFishConfig s6 .reel
    s3.fishHp = 60 ∧ s3.wrongActions = 1 ∧
      s5.fishHp = 70 ∧ s5.wrongActions = 2 ∧
      s7.phase = .failed ∧ s7.wrongActions = 3 ∧ s7.fishHp = 80 := by
  decide

theorem sample_fish_timeout_trace :
    let s1 := fishStepTotal sampleFishConfig sampleFishIdle (.startCast 100 10)
    let s2 := fishStepTotal sampleFishConfig s1 (.fishBite .resting)
    let s3 := fishStepTotal sampleFishConfig s2 (.tickTimer 10)
    s3.phase = .failed ∧ s3.timer = 0 := by
  decide

theorem sample_fish_cancel_and_absorbing :
    let s1 := fishStepTotal sampleFishConfig sampleFishIdle (.startCast 100 20)
    let s2 := fishStepTotal sampleFishConfig s1 .cancel
    s2.phase = .cancelled ∧
      fishStep sampleFishConfig s2 (.fishBite .resting) = none ∧
      fishStepTotal sampleFishConfig s2 (.fishBite .resting) = s2 := by
  decide

theorem sample_fish_finish_before_zero_hp_rejected :
    let s1 := fishStepTotal sampleFishConfig sampleFishIdle (.startCast 100 20)
    let s2 := fishStepTotal sampleFishConfig s1 (.fishBite .resting)
    fishStep sampleFishConfig s2 .finish = none := by
  decide

theorem sample_fish_cast_disallowed_rejected :
    fishStep sampleFishConfig { sampleFishIdle with inWater := false }
      (.startCast 60 30) = none := by
  decide

/-! ### Dimensional Rift FSM invariants -/

theorem riftStep_preserves_wellFormed (cfg : RiftConfig) (st st' : RiftState)
    (act : RiftAction) (hWf : st.wellFormed cfg)
    (hStep : riftStep cfg st act = some st') :
    st'.wellFormed cfg := by
  rcases hWf with ⟨hHops, hBoss, hInactive, hTime⟩
  cases act with
  | enterRift partySize minLvl q635 startRoom =>
    unfold riftStep at hStep
    dsimp only at hStep
    split at hStep
    · injection hStep with hEq
      subst hEq
      refine ⟨Nat.zero_le _, ?_, ?_, Nat.le_refl _⟩
      · intro h; cases h
      · intro h; cases h
    · cases hStep
  | jumpRoom nextRoom =>
    unfold riftStep at hStep
    dsimp only at hStep
    split at hStep
    · injection hStep with hEq
      subst hEq
      rename_i hCond
      simp only [Bool.and_eq_true, decide_eq_true_eq] at hCond
      have hNotBoss : st.inBossRoom = false := by
        cases h : st.inBossRoom with
        | false => rfl
        | true =>
          have hb := (hBoss h).2
          have hRoom : st.phase = .inRoom := by
            rcases hCond with ⟨⟨hP, _⟩, _⟩
            exact hP
          rw [hRoom] at hb
          cases hb
      refine ⟨by dsimp only; omega, ?_, ?_, hTime⟩
      · intro hb
        rw [hNotBoss] at hb
        cases hb
      · intro hAct
        have hA : st.active = true := hCond.1.2
        rw [hA] at hAct
        cases hAct
    · cases hStep
  | enterBossRoom bossRoom =>
    unfold riftStep at hStep
    dsimp only at hStep
    split at hStep
    · injection hStep with hEq
      subst hEq
      rename_i hCond
      simp only [Bool.and_eq_true, decide_eq_true_eq] at hCond
      refine ⟨by dsimp only; omega, ?_, ?_, hTime⟩
      · intro _; exact ⟨hCond.1.2, rfl⟩
      · intro hAct
        have hA : st.active = true := hCond.1.2
        rw [hA] at hAct
        cases hAct
    · cases hStep
  | tickTime dt =>
    unfold riftStep at hStep
    dsimp only at hStep
    split at hStep
    · split at hStep
      · injection hStep with hEq
        subst hEq
        exact ⟨Nat.zero_le _, by simp, by simp, Nat.zero_le _⟩
      · injection hStep with hEq
        subst hEq
        refine ⟨hHops, hBoss, hInactive, Nat.le_trans (Nat.sub_le _ _) hTime⟩
    · cases hStep
  | exitRift =>
    unfold riftStep at hStep
    dsimp only at hStep
    split at hStep
    · injection hStep with hEq
      subst hEq
      exact ⟨Nat.zero_le _, by simp, by simp, Nat.zero_le _⟩
    · cases hStep
  | timeout =>
    unfold riftStep at hStep
    dsimp only at hStep
    split at hStep
    · injection hStep with hEq
      subst hEq
      exact ⟨Nat.zero_le _, by simp, by simp, Nat.zero_le _⟩
    · cases hStep

theorem riftStep_enter_consumes_fragments (cfg : RiftConfig) (st st' : RiftState)
    (partySize minLvl : Nat) (q635 : Bool) (startRoom : Nat)
    (hStep : riftStep cfg st (.enterRift partySize minLvl q635 startRoom) = some st') :
    st'.fragments + cfg.fragmentFee = st.fragments ∧
      st'.active = true ∧ st'.hops = 0 ∧ st'.inBossRoom = false := by
  unfold riftStep at hStep
  dsimp only at hStep
  split at hStep
  · injection hStep with hEq
    subst hEq
    rename_i hCond
    simp only [Bool.and_eq_true, decide_eq_true_eq] at hCond
    have hFee : cfg.fragmentFee ≤ st.fragments := hCond.2
    refine ⟨by dsimp only; omega, rfl, rfl, rfl⟩
  · cases hStep

theorem riftStep_fragments_nonincreasing (cfg : RiftConfig) (st st' : RiftState)
    (act : RiftAction) (hStep : riftStep cfg st act = some st') :
    st'.fragments ≤ st.fragments := by
  cases act with
  | enterRift p l q r =>
    have h := (riftStep_enter_consumes_fragments cfg st st' p l q r hStep).1
    omega
  | jumpRoom r =>
    unfold riftStep at hStep; dsimp only at hStep
    split at hStep
    · injection hStep with hEq; subst hEq; exact Nat.le_refl _
    · cases hStep
  | enterBossRoom r =>
    unfold riftStep at hStep; dsimp only at hStep
    split at hStep
    · injection hStep with hEq; subst hEq; exact Nat.le_refl _
    · cases hStep
  | tickTime dt =>
    unfold riftStep at hStep; dsimp only at hStep
    split at hStep
    · split at hStep
      · injection hStep with hEq; subst hEq; exact Nat.le_refl _
      · injection hStep with hEq; subst hEq; exact Nat.le_refl _
    · cases hStep
  | exitRift =>
    unfold riftStep at hStep; dsimp only at hStep
    split at hStep
    · injection hStep with hEq; subst hEq; exact Nat.le_refl _
    · cases hStep
  | timeout =>
    unfold riftStep at hStep; dsimp only at hStep
    split at hStep
    · injection hStep with hEq; subst hEq; exact Nat.le_refl _
    · cases hStep

theorem riftStep_jump_blocked_at_maxHops (cfg : RiftConfig) (st : RiftState)
    (nextRoom : Nat) (hMax : cfg.maxHops ≤ st.hops) :
    riftStep cfg st (.jumpRoom nextRoom) = none := by
  unfold riftStep
  have hNotLt : ¬ (st.hops < cfg.maxHops) := by omega
  simp [hNotLt]

theorem riftStep_exit_clears_active (cfg : RiftConfig) (st st' : RiftState)
    (hStep : riftStep cfg st .exitRift = some st') :
    st'.phase = .exited ∧ st'.active = false ∧
      st'.inBossRoom = false ∧ st'.hops = 0 ∧ st'.partySize = 0 := by
  unfold riftStep at hStep
  dsimp only at hStep
  split at hStep
  · injection hStep with hEq
    subst hEq
    exact ⟨rfl, rfl, rfl, rfl, rfl⟩
  · cases hStep

theorem riftStep_timeout_clears_active (cfg : RiftConfig) (st st' : RiftState)
    (hStep : riftStep cfg st .timeout = some st') :
    st'.phase = .timedOut ∧ st'.active = false ∧
      st'.inBossRoom = false ∧ st'.hops = 0 ∧ st'.partySize = 0 := by
  unfold riftStep at hStep
  dsimp only at hStep
  split at hStep
  · injection hStep with hEq
    subst hEq
    exact ⟨rfl, rfl, rfl, rfl, rfl⟩
  · cases hStep

/-! ### Dimensional Rift concrete transition lemmas -/

def sampleRiftConfig : RiftConfig :=
  { base := { roomCount := 8, partyMin := 2, partyMax := 9, minLevel := 30, requiresQ635 := true },
    fragmentFee := 18, maxHops := 2, maxDuration := 2400 }

def sampleRiftOutside : RiftState :=
  { phase := .outside, active := false, fragments := 50, hops := 0,
    roomIndex := 0, inBossRoom := false, remainingTime := 0, partySize := 0 }

theorem sample_rift_enter_jump_boss_exit :
    let s1 := riftStepTotal sampleRiftConfig sampleRiftOutside (.enterRift 4 40 true 1)
    let s2 := riftStepTotal sampleRiftConfig s1 (.jumpRoom 3)
    let s3 := riftStepTotal sampleRiftConfig s2 (.enterBossRoom 7)
    let s4 := riftStepTotal sampleRiftConfig s3 .exitRift
    s1.fragments = 32 ∧ s1.active = true ∧
      s2.hops = 1 ∧ s2.roomIndex = 3 ∧
      s3.hops = 2 ∧ s3.inBossRoom = true ∧ s3.phase = .inBossRoom ∧
      s4.phase = .exited ∧ s4.active = false ∧ s4.inBossRoom = false ∧ s4.hops = 0 := by
  decide

theorem sample_rift_hop_limit_rejected :
    let s1 := riftStepTotal sampleRiftConfig sampleRiftOutside (.enterRift 4 40 true 1)
    let s2 := riftStepTotal sampleRiftConfig s1 (.jumpRoom 2)
    let s3 := riftStepTotal sampleRiftConfig s2 (.jumpRoom 4)
    riftStep sampleRiftConfig s3 (.jumpRoom 5) = none ∧
      riftStep sampleRiftConfig s3 (.enterBossRoom 7) = none := by
  decide

theorem sample_rift_small_party_rejected :
    riftStep sampleRiftConfig sampleRiftOutside (.enterRift 1 40 true 1) = none := by
  decide

theorem sample_rift_insufficient_fragments_rejected :
    riftStep sampleRiftConfig { sampleRiftOutside with fragments := 17 }
      (.enterRift 4 40 true 1) = none := by
  decide

theorem sample_rift_missing_q635_rejected :
    riftStep sampleRiftConfig sampleRiftOutside (.enterRift 4 40 false 1) = none := by
  decide

end C4Spec.Proofs.FishingRift
