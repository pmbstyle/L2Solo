import C4Spec.FishingRift

/-! Clean-room proofs for the Fishing and Dimensional Rift finite state
    machines. Every theorem is audited in `C4Spec/CheckAxioms.lean`. -/

namespace C4Spec.Proofs.FishingRift

open C4Spec.FishingRift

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

theorem fishStep_preserves_wellFormed (cfg : FishConfig) (st st' : FishState)
    (act : FishAction) (hWf : st.wellFormed cfg)
    (hStep : fishStep cfg st act = some st') :
    st'.wellFormed cfg := by
  rcases hWf with ⟨hHp, hTen, hTim⟩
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
        rcases hCond with ⟨⟨⟨⟨_, _⟩, _⟩, _⟩, _, hHpMax, _, hTimMax⟩
        exact ⟨hHpMax, Nat.zero_le _, hTimMax⟩
      · cases hStep
    | fishBite =>
      dsimp only at hStep
      split at hStep
      · injection hStep with hEq
        subst hEq
        exact ⟨hHp, hTen, hTim⟩
      · cases hStep
    | pump =>
      dsimp only at hStep
      split at hStep
      · split at hStep
        · injection hStep with hEq
          subst hEq
          exact ⟨Nat.le_trans (Nat.sub_le _ _) hHp, Nat.le_refl _, hTim⟩
        · injection hStep with hEq
          subst hEq
          rename_i hNoBreak
          exact ⟨Nat.le_trans (Nat.sub_le _ _) hHp, Nat.le_of_not_lt hNoBreak, hTim⟩
      · cases hStep
    | reel =>
      dsimp only at hStep
      split at hStep
      · injection hStep with hEq
        subst hEq
        exact ⟨Nat.le_trans (Nat.sub_le _ _) hHp, Nat.le_trans (Nat.sub_le _ _) hTen, hTim⟩
      · cases hStep
    | tickTimer dt =>
      dsimp only at hStep
      cases hPh : st.phase with
      | casting =>
        simp only [hPh] at hStep
        split at hStep
        · injection hStep with hEq
          subst hEq
          exact ⟨hHp, hTen, Nat.zero_le _⟩
        · injection hStep with hEq
          subst hEq
          exact ⟨hHp, hTen, Nat.le_trans (Nat.sub_le _ _) hTim⟩
      | fighting =>
        simp only [hPh] at hStep
        split at hStep
        · injection hStep with hEq
          subst hEq
          exact ⟨hHp, hTen, Nat.zero_le _⟩
        · injection hStep with hEq
          subst hEq
          exact ⟨hHp, hTen, Nat.le_trans (Nat.sub_le _ _) hTim⟩
      | idle => simp only [hPh] at hStep; cases hStep
      | won => simp only [hPh] at hStep; cases hStep
      | failed => simp only [hPh] at hStep; cases hStep
      | cancelled => simp only [hPh] at hStep; cases hStep
    | cancel =>
      dsimp only at hStep
      split at hStep
      · injection hStep with hEq
        subst hEq
        exact ⟨hHp, Nat.zero_le _, Nat.zero_le _⟩
      · cases hStep
    | finish =>
      dsimp only at hStep
      split at hStep
      · split at hStep
        · injection hStep with hEq
          subst hEq
          exact ⟨hHp, Nat.zero_le _, hTim⟩
        · split at hStep
          · injection hStep with hEq
            subst hEq
            exact ⟨hHp, Nat.zero_le _, hTim⟩
          · cases hStep
      · cases hStep

theorem fishStep_finish_won_iff (cfg : FishConfig) (st : FishState)
    (hFight : st.phase = .fighting) :
    (∃ st', fishStep cfg st .finish = some st' ∧ st'.phase = .won) ↔
      st.fishHp = 0 ∧ 0 < st.timer := by
  unfold fishStep
  simp only [hFight, FishPhase.isTerminal, Bool.false_eq_true, ↓reduceIte,
    Bool.and_eq_true, decide_eq_true_eq]
  constructor
  · intro ⟨st', hEq, hWon⟩
    by_cases h1 : st.fishHp = 0 ∧ 0 < st.timer
    · exact h1
    · simp only [h1, ↓reduceIte] at hEq
      by_cases h2 : st.timer = 0
      · simp only [h2, ↓reduceIte] at hEq
        injection hEq with hSt
        subst hSt
        cases hWon
      · simp only [h2, ↓reduceIte] at hEq
        cases hEq
  · intro ⟨hHp0, hTimPos⟩
    exact ⟨{ st with phase := .won, tension := 0 }, by simp [hHp0, hTimPos], rfl⟩

theorem fishStep_timeout_fails (cfg : FishConfig) (st : FishState) (dt : Nat)
    (hFight : st.phase = .fighting) (hExp : st.timer ≤ dt) :
    ∃ st', fishStep cfg st (.tickTimer dt) = some st' ∧
      st'.phase = .failed ∧ st'.timer = 0 := by
  unfold fishStep
  simp [hFight, FishPhase.isTerminal, hExp]

theorem fishStep_broken_line_fails (cfg : FishConfig) (st : FishState)
    (hFight : st.phase = .fighting) (hTim : 0 < st.timer) (hHp : 0 < st.fishHp)
    (hBreak : cfg.maxTension < st.tension + cfg.pumpTension) :
    ∃ st', fishStep cfg st .pump = some st' ∧
      st'.phase = .failed ∧ st'.tension = cfg.maxTension := by
  unfold fishStep
  simp [hFight, FishPhase.isTerminal, hTim, hHp, hBreak]

/-! ### Fishing concrete transition lemmas -/

def sampleFishConfig : FishConfig :=
  { maxHp := 100, maxTension := 50, maxTimer := 60,
    pumpDmg := 40, pumpTension := 30, reelDmg := 30, reelTensionRelief := 20 }

def sampleFishIdle : FishState :=
  { phase := .idle, fishHp := 0, tension := 0, timer := 0,
    hasRod := true, inWater := true, hasLure := true }

theorem sample_fish_win_trace :
    let s1 := fishStepTotal sampleFishConfig sampleFishIdle (.startCast 60 30)
    let s2 := fishStepTotal sampleFishConfig s1 .fishBite
    let s3 := fishStepTotal sampleFishConfig s2 .pump
    let s4 := fishStepTotal sampleFishConfig s3 .reel
    let s5 := fishStepTotal sampleFishConfig s4 .finish
    s3.fishHp = 20 ∧ s3.tension = 30 ∧
      s4.fishHp = 0 ∧ s4.tension = 10 ∧
      s5.phase = .won := by
  decide

theorem sample_fish_broken_line_trace :
    let s1 := fishStepTotal sampleFishConfig sampleFishIdle (.startCast 100 30)
    let s2 := fishStepTotal sampleFishConfig s1 .fishBite
    let s3 := fishStepTotal sampleFishConfig s2 .pump
    let s4 := fishStepTotal sampleFishConfig s3 .pump
    s4.phase = .failed ∧ s4.tension = 50 := by
  decide

theorem sample_fish_timeout_trace :
    let s1 := fishStepTotal sampleFishConfig sampleFishIdle (.startCast 100 10)
    let s2 := fishStepTotal sampleFishConfig s1 .fishBite
    let s3 := fishStepTotal sampleFishConfig s2 (.tickTimer 10)
    s3.phase = .failed ∧ s3.timer = 0 := by
  decide

theorem sample_fish_cancel_and_absorbing :
    let s1 := fishStepTotal sampleFishConfig sampleFishIdle (.startCast 100 20)
    let s2 := fishStepTotal sampleFishConfig s1 .cancel
    s2.phase = .cancelled ∧
      fishStep sampleFishConfig s2 .fishBite = none ∧
      fishStepTotal sampleFishConfig s2 .fishBite = s2 := by
  decide

theorem sample_fish_finish_before_zero_hp_rejected :
    let s1 := fishStepTotal sampleFishConfig sampleFishIdle (.startCast 100 20)
    let s2 := fishStepTotal sampleFishConfig s1 .fishBite
    fishStep sampleFishConfig s2 .finish = none := by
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
