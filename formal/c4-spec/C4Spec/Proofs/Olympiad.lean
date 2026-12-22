import C4Spec.Olympiad

/-! Clean-room proofs for the Olympiad arena state machine, point-transfer
    conservation/floor/cap bounds, Noblesse eligibility guards, and hero
    selection uniqueness. Every theorem is audited in
    `C4Spec/CheckAxioms.lean`. -/

namespace C4Spec.Proofs.Olympiad

open C4Spec.Social C4Spec.Olympiad

/-! ### Stake transfer, floor, cap, and conservation -/

theorem stakeTransfer_zero_divisor (w l : Nat) :
    stakeTransfer 0 w l = 0 := by
  unfold stakeTransfer
  simp

theorem stakeTransfer_eq_social (p : OlympiadParams) (w l : Nat) :
    stakeTransfer p.winTransferDivisor w l = olympiadPointTransfer p w l := by
  unfold stakeTransfer olympiadPointTransfer
  by_cases h : p.winTransferDivisor = 0
  · simp [h]
  · simp [h]

theorem stakeTransfer_le_loser (divisor w l : Nat) :
    stakeTransfer divisor w l ≤ l := by
  unfold stakeTransfer
  by_cases h : divisor = 0
  · simp [h]
  · simp only [h, ↓reduceIte]
    exact Nat.le_trans (Nat.min_le_right _ _) (Nat.div_le_self l divisor)

theorem stakeTransfer_le_winner (divisor w l : Nat) :
    stakeTransfer divisor w l ≤ w := by
  unfold stakeTransfer
  by_cases h : divisor = 0
  · simp [h]
  · simp only [h, ↓reduceIte]
    exact Nat.le_trans (Nat.min_le_left _ _) (Nat.div_le_self w divisor)

theorem applyStakeUpdate_winner_le_cap (divisor w l cap : Nat) (hW : w ≤ cap) :
    (applyStakeUpdate divisor w l cap).1 ≤ cap := by
  unfold applyStakeUpdate
  dsimp only
  have hMin : min (stakeTransfer divisor w l) (cap - w) ≤ cap - w := Nat.min_le_right _ _
  omega

theorem applyStakeUpdate_loser_eq_sub (divisor w l cap : Nat) :
    (applyStakeUpdate divisor w l cap).2 =
      l - min (stakeTransfer divisor w l) (cap - w) := rfl

theorem applyStakeUpdate_loser_le_before (divisor w l cap : Nat) :
    (applyStakeUpdate divisor w l cap).2 ≤ l := by
  unfold applyStakeUpdate
  exact Nat.sub_le l _

theorem applyStakeUpdate_conserves (divisor w l cap : Nat) :
    (applyStakeUpdate divisor w l cap).1 + (applyStakeUpdate divisor w l cap).2 = w + l := by
  unfold applyStakeUpdate
  dsimp only
  have hLeRaw : stakeTransfer divisor w l ≤ l := stakeTransfer_le_loser divisor w l
  have hLe : min (stakeTransfer divisor w l) (cap - w) ≤ l :=
    Nat.le_trans (Nat.min_le_left _ _) hLeRaw
  omega

theorem applyStakeUpdate_no_creation (divisor w l cap : Nat) :
    (applyStakeUpdate divisor w l cap).1 + (applyStakeUpdate divisor w l cap).2 ≤ w + l := by
  unfold applyStakeUpdate
  dsimp only
  have hLeRaw : stakeTransfer divisor w l ≤ l := stakeTransfer_le_loser divisor w l
  have hLe : min (stakeTransfer divisor w l) (cap - w) ≤ l :=
    Nat.le_trans (Nat.min_le_left _ _) hLeRaw
  omega

theorem applyStakeUpdate_matches_social (p : OlympiadParams)
    (w l cap : Nat) (hCap : w + olympiadPointTransfer p w l ≤ cap) :
    applyStakeUpdate p.winTransferDivisor w l cap = olympiadApplyPointTransfer p w l := by
  unfold applyStakeUpdate olympiadApplyPointTransfer
  dsimp only
  rw [stakeTransfer_eq_social p w l]
  have hDiff : olympiadPointTransfer p w l ≤ cap - w := by omega
  rw [Nat.min_eq_left hDiff]

/-! ### Noblesse and eligibility guards -/

theorem canRegister_iff (p : OlympiadParams) (windowOpen : Bool) (c : OlyContestant) :
    canRegister p windowOpen c = true ↔
      windowOpen = true ∧ c.phase = .idle ∧
        olympiadEligible p c.toEntry = true := by
  unfold canRegister
  simp [Bool.and_eq_true, decide_eq_true_eq, and_assoc]

theorem canRegister_non_noblesse_false (p : OlympiadParams) (windowOpen : Bool)
    (c : OlyContestant) (hReq : p.requiresNoblesse = true) (hNob : c.noblesse = false) :
    canRegister p windowOpen c = false := by
  unfold canRegister olympiadEligible OlyContestant.toEntry
  simp [hReq, hNob]

theorem canRegister_window_closed_false (p : OlympiadParams) (c : OlyContestant) :
    canRegister p false c = false := by
  unfold canRegister
  simp

theorem canStartMatch_iff (p : OlympiadParams) (windowOpen : Bool)
    (a b : OlyContestant) :
    canStartMatch p windowOpen a b = true ↔
      windowOpen = true ∧ a.charId ≠ b.charId ∧
        a.phase = .registered ∧ b.phase = .registered ∧
        olympiadEligible p a.toEntry = true ∧
        olympiadEligible p b.toEntry = true := by
  unfold canStartMatch
  simp [Bool.and_eq_true, decide_eq_true_eq, and_assoc]

theorem canStartMatch_non_noblesse_a_false (p : OlympiadParams) (windowOpen : Bool)
    (a b : OlyContestant) (hReq : p.requiresNoblesse = true) (hNob : a.noblesse = false) :
    canStartMatch p windowOpen a b = false := by
  unfold canStartMatch olympiadEligible OlyContestant.toEntry
  simp [hReq, hNob]

theorem canStartMatch_non_noblesse_b_false (p : OlympiadParams) (windowOpen : Bool)
    (a b : OlyContestant) (hReq : p.requiresNoblesse = true) (hNob : b.noblesse = false) :
    canStartMatch p windowOpen a b = false := by
  unfold canStartMatch olympiadEligible OlyContestant.toEntry
  simp [hReq, hNob]

/-! ### FSM well-formedness preservation -/

theorem settleMatch_preserves_wellFormed (p : OlympiadParams) (st st' : OlyState)
    (aWon : Bool) (hWf : st.wellFormed)
    (hSettle : settleMatch p st aWon = some st') :
    st'.wellFormed := by
  rcases hWf with ⟨hAp, hBp, _⟩
  unfold settleMatch at hSettle
  split at hSettle
  · cases aWon with
    | true =>
      simp only [↓reduceIte] at hSettle
      injection hSettle with hEq
      subst hEq
      refine ⟨applyStakeUpdate_winner_le_cap _ _ _ _ hAp,
        Nat.le_trans (applyStakeUpdate_loser_le_before p.winTransferDivisor st.a.points st.b.points st.maxPoints) hBp, ?_⟩
      simp
    | false =>
      simp only [Bool.false_eq_true, ↓reduceIte] at hSettle
      injection hSettle with hEq
      subst hEq
      refine ⟨Nat.le_trans (applyStakeUpdate_loser_le_before p.winTransferDivisor st.b.points st.a.points st.maxPoints) hAp,
        applyStakeUpdate_winner_le_cap _ _ _ _ hBp, ?_⟩
      simp
  · cases hSettle

theorem olyStep_forfeit_eq_matchFinish (p : OlympiadParams) (st : OlyState)
    (isA : Bool)
    (hPhase : if isA then st.a.phase = .inMatch else st.b.phase = .inMatch) :
    olyStep p st (.withdraw isA) = olyStep p st (.matchFinish (!isA)) := by
  cases isA with
  | true =>
    simp only [↓reduceIte] at hPhase
    simp [olyStep, hPhase]
  | false =>
    simp only [Bool.false_eq_true, ↓reduceIte] at hPhase
    simp [olyStep, hPhase]

theorem olyStep_forfeit_conserves (p : OlympiadParams) (st st' : OlyState)
    (isA : Bool)
    (hPhase : if isA then st.a.phase = .inMatch else st.b.phase = .inMatch)
    (hStep : olyStep p st (.withdraw isA) = some st') :
    st'.a.points + st'.b.points = st.a.points + st.b.points ∧
      st'.a.matchCount = st.a.matchCount + 1 ∧
      st'.b.matchCount = st.b.matchCount + 1 ∧
      (if isA then st'.b.wins = st.b.wins + 1 ∧ st'.a.losses = st.a.losses + 1
       else st'.a.wins = st.a.wins + 1 ∧ st'.b.losses = st.b.losses + 1) ∧
      st'.matchActive = false ∧
      st'.a.phase = .finished ∧
      st'.b.phase = .finished := by
  rw [olyStep_forfeit_eq_matchFinish p st isA hPhase] at hStep
  cases isA with
  | true =>
    simp only [Bool.not_true] at hStep
    simp only [↓reduceIte]
    dsimp only [olyStep] at hStep
    unfold settleMatch at hStep
    split at hStep
    · simp only [Bool.false_eq_true, ↓reduceIte] at hStep
      injection hStep with hEq
      subst hEq
      have hCons := applyStakeUpdate_conserves p.winTransferDivisor st.b.points st.a.points st.maxPoints
      refine ⟨by dsimp only; omega, rfl, rfl, ⟨rfl, rfl⟩, rfl, rfl, rfl⟩
    · cases hStep
  | false =>
    simp only [Bool.not_false] at hStep
    simp only [Bool.false_eq_true, ↓reduceIte]
    dsimp only [olyStep] at hStep
    unfold settleMatch at hStep
    split at hStep
    · simp only [↓reduceIte] at hStep
      injection hStep with hEq
      subst hEq
      have hCons := applyStakeUpdate_conserves p.winTransferDivisor st.a.points st.b.points st.maxPoints
      refine ⟨by dsimp only; omega, rfl, rfl, ⟨rfl, rfl⟩, rfl, rfl, rfl⟩
    · cases hStep

theorem olyStep_preserves_wellFormed (p : OlympiadParams) (st st' : OlyState)
    (act : OlyAction) (hWf : st.wellFormed)
    (hStep : olyStep p st act = some st') :
    st'.wellFormed := by
  have hWfCopy := hWf
  rcases hWf with ⟨hAp, hBp, hAct⟩
  cases act with
  | register isA =>
    cases isA with
    | true =>
      simp [olyStep] at hStep
      rcases hStep with ⟨hCond, hEq⟩
      subst hEq
      have hIdle : st.a.phase = .idle :=
        ((canRegister_iff p st.windowOpen st.a).mp hCond).2.1
      refine ⟨hAp, hBp, ?_⟩
      constructor
      · intro hM
        have := hAct.mp hM
        rw [hIdle] at this
        cases this.1
      · intro hM
        cases hM.1
    | false =>
      simp [olyStep] at hStep
      rcases hStep with ⟨hCond, hEq⟩
      subst hEq
      have hIdle : st.b.phase = .idle :=
        ((canRegister_iff p st.windowOpen st.b).mp hCond).2.1
      refine ⟨hAp, hBp, ?_⟩
      constructor
      · intro hM
        have := hAct.mp hM
        rw [hIdle] at this
        cases this.2
      · intro hM
        cases hM.2
  | withdraw isA =>
    cases isA with
    | true =>
      unfold olyStep at hStep
      dsimp only at hStep
      cases hPa : st.a.phase with
      | registered =>
        simp [hPa] at hStep
        subst hStep
        refine ⟨hAp, hBp, ?_⟩
        constructor
        · intro hM
          have := hAct.mp hM
          rw [hPa] at this
          cases this.1
        · intro hM
          cases hM.1
      | inMatch =>
        simp [hPa] at hStep
        exact settleMatch_preserves_wellFormed p st st' false hWfCopy hStep
      | idle => simp [hPa] at hStep
      | finished => simp [hPa] at hStep
    | false =>
      unfold olyStep at hStep
      dsimp only at hStep
      cases hPb : st.b.phase with
      | registered =>
        simp [hPb] at hStep
        subst hStep
        refine ⟨hAp, hBp, ?_⟩
        constructor
        · intro hM
          have := hAct.mp hM
          rw [hPb] at this
          cases this.2
        · intro hM
          cases hM.2
      | inMatch =>
        simp [hPb] at hStep
        exact settleMatch_preserves_wellFormed p st st' true hWfCopy hStep
      | idle => simp [hPb] at hStep
      | finished => simp [hPb] at hStep
  | matchStart =>
    unfold olyStep at hStep
    dsimp only at hStep
    split at hStep
    · injection hStep with hEq
      subst hEq
      simp [OlyState.wellFormed, hAp, hBp]
    · cases hStep
  | matchFinish aWon =>
    unfold olyStep at hStep
    exact settleMatch_preserves_wellFormed p st st' aWon hWfCopy hStep
  | returnToIdle isA =>
    cases isA with
    | true =>
      simp [olyStep] at hStep
      rcases hStep with ⟨hNotAct, _, hEq⟩
      subst hEq
      refine ⟨hAp, hBp, ?_⟩
      simp [hNotAct]
    | false =>
      simp [olyStep] at hStep
      rcases hStep with ⟨hNotAct, _, hEq⟩
      subst hEq
      refine ⟨hAp, hBp, ?_⟩
      simp [hNotAct]
  | resetPeriod =>
    simp [olyStep] at hStep
    rcases hStep with ⟨_, hEq⟩
    subst hEq
    refine ⟨Nat.zero_le _, Nat.zero_le _, ?_⟩
    simp [resetContestant, olympiadSeasonReset]
  | grantPeriodPoints =>
    simp [olyStep] at hStep
    rcases hStep with ⟨⟨⟨⟨⟨⟨⟨hNotAct, hIdleA⟩, _⟩, _⟩, _⟩, _⟩, _⟩, hEq⟩
    subst hEq
    refine ⟨Nat.min_le_left _ _, Nat.min_le_left _ _, ?_⟩
    simp [hNotAct, hIdleA]

theorem olyStep_grantPeriodPoints_sets_initial (p : OlympiadParams) (st st' : OlyState)
    (hStep : olyStep p st .grantPeriodPoints = some st') :
    st'.period = st.period ∧
      st'.matchActive = false ∧
      st'.a.points = min st.maxPoints p.initialPoints ∧
      st'.b.points = min st.maxPoints p.initialPoints ∧
      st'.a.matchCount = 0 ∧ st'.b.matchCount = 0 ∧
      st'.a.wins = st.a.wins ∧ st'.b.wins = st.b.wins ∧
      st'.a.losses = st.a.losses ∧ st'.b.losses = st.b.losses := by
  simp [olyStep] at hStep
  rcases hStep with ⟨⟨⟨⟨⟨⟨⟨hNotAct, _⟩, _⟩, _⟩, _⟩, hMcA⟩, hMcB⟩, hEq⟩
  subst hEq
  simp [hNotAct, hMcA, hMcB]

theorem olyStep_returnToIdle_preserves_stats (p : OlympiadParams) (st st' : OlyState)
    (isA : Bool) (hStep : olyStep p st (.returnToIdle isA) = some st') :
    st'.period = st.period ∧
      st'.matchActive = st.matchActive ∧
      st'.a.points = st.a.points ∧ st'.b.points = st.b.points ∧
      st'.a.previousPoints = st.a.previousPoints ∧ st'.b.previousPoints = st.b.previousPoints ∧
      st'.a.matchCount = st.a.matchCount ∧ st'.b.matchCount = st.b.matchCount ∧
      st'.a.wins = st.a.wins ∧ st'.b.wins = st.b.wins ∧
      st'.a.losses = st.a.losses ∧ st'.b.losses = st.b.losses ∧
      st'.a.classId = st.a.classId ∧ st'.b.classId = st.b.classId ∧
      st'.a.noblesse = st.a.noblesse ∧ st'.b.noblesse = st.b.noblesse ∧
      (if isA then st'.a.phase = .idle ∧ st'.b.phase = st.b.phase
       else st'.b.phase = .idle ∧ st'.a.phase = st.a.phase) := by
  cases isA with
  | true =>
    simp [olyStep] at hStep
    rcases hStep with ⟨_, _, hEq⟩
    subst hEq
    simp
  | false =>
    simp [olyStep] at hStep
    rcases hStep with ⟨_, _, hEq⟩
    subst hEq
    simp

theorem olyStep_returnToIdle_non_finished_none (p : OlympiadParams) (st : OlyState)
    (isA : Bool) (hNotFin : if isA then st.a.phase ≠ .finished else st.b.phase ≠ .finished) :
    olyStep p st (.returnToIdle isA) = none := by
  cases isA with
  | true =>
    simp only [↓reduceIte] at hNotFin
    simp [olyStep, hNotFin]
  | false =>
    simp only [Bool.false_eq_true, ↓reduceIte] at hNotFin
    simp [olyStep, hNotFin]

theorem olyStep_matchFinish_requires_active (p : OlympiadParams) (st : OlyState)
    (aWon : Bool) (hIdle : st.matchActive = false) :
    olyStep p st (.matchFinish aWon) = none := by
  unfold olyStep settleMatch
  simp [hIdle]

theorem olyStep_resetPeriod_increments (p : OlympiadParams) (st st' : OlyState)
    (hStep : olyStep p st .resetPeriod = some st') :
    st'.period = st.period + 1 ∧
      st'.matchActive = false ∧
      st'.a.points = 0 ∧ st'.b.points = 0 ∧
      st'.a.matchCount = 0 ∧ st'.b.matchCount = 0 ∧
      st'.a.wins = 0 ∧ st'.b.wins = 0 ∧
      st'.a.losses = 0 ∧ st'.b.losses = 0 ∧
      st'.a.previousPoints = st.a.points ∧
      st'.b.previousPoints = st.b.points := by
  simp [olyStep] at hStep
  rcases hStep with ⟨_, hEq⟩
  subst hEq
  simp [resetContestant, olympiadSeasonReset]

/-! ### Hero status selection invariants -/

theorem selectClassHero_length_le_one (p : OlympiadParams) (entries : List OlympiadEntry)
    (classId : Nat) :
    (selectClassHero p entries classId).length ≤ 1 := by
  unfold selectClassHero olympiadHeroesForClass
  cases entries.find? (fun e => olympiadHeroTop p entries classId e) <;> simp

theorem selectClassHero_unique_winner (p : OlympiadParams) (entries : List OlympiadEntry)
    (classId : Nat) {e1 e2 : OlympiadEntry}
    (h1 : e1 ∈ selectClassHero p entries classId)
    (h2 : e2 ∈ selectClassHero p entries classId) :
    e1 = e2 := by
  unfold selectClassHero olympiadHeroesForClass at h1 h2
  cases hf : entries.find? (fun e => olympiadHeroTop p entries classId e) with
  | none =>
    rw [hf] at h1
    cases h1
  | some w =>
    rw [hf] at h1 h2
    simp only [List.mem_singleton] at h1 h2
    rw [h1, h2]

theorem selectClassHero_mem_satisfies_thresholds (p : OlympiadParams)
    (entries : List OlympiadEntry) (classId : Nat) {e : OlympiadEntry}
    (hMem : e ∈ selectClassHero p entries classId) :
    e.classId = classId ∧
      p.heroMinMatches ≤ e.matchCount ∧
      p.heroMinWins ≤ e.wins ∧
      (p.requiresNoblesse → e.noblesse = true) ∧
      olympiadHeroTop p entries classId e = true := by
  unfold selectClassHero olympiadHeroesForClass at hMem
  cases hf : entries.find? (fun x => olympiadHeroTop p entries classId x) with
  | none =>
    rw [hf] at hMem
    cases hMem
  | some w =>
    rw [hf] at hMem
    simp only [List.mem_singleton] at hMem
    subst hMem
    have hTop : olympiadHeroTop p entries classId e = true :=
      List.find?_some hf
    have hParts :
        ((decide (e.classId = classId) && olympiadHeroCandidate p e &&
          decide (entries.countP (fun x => decide (x = e)) = 1)) = true) := by
      unfold olympiadHeroTop at hTop
      exact (Bool.and_eq_true _ _).mp hTop |>.1
    have hClsCand : (decide (e.classId = classId) && olympiadHeroCandidate p e) = true :=
      (Bool.and_eq_true _ _).mp hParts |>.1
    have hCls : e.classId = classId :=
      of_decide_eq_true ((Bool.and_eq_true _ _).mp hClsCand |>.1)
    have hCand : olympiadHeroCandidate p e = true :=
      (Bool.and_eq_true _ _).mp hClsCand |>.2
    unfold olympiadHeroCandidate at hCand
    have hElig := (Bool.and_eq_true _ _).mp hCand |>.1
    have hMin := of_decide_eq_true ((Bool.and_eq_true _ _).mp hCand |>.2)
    unfold olympiadEligible at hElig
    have hEligP := of_decide_eq_true hElig
    exact ⟨hCls, hMin.1, hMin.2, hEligP.1, hTop⟩

theorem heroTop_false_on_exact_tie (p : OlympiadParams) (entries : List OlympiadEntry)
    (classId : Nat) (x y : OlympiadEntry)
    (hyMem : y ∈ entries)
    (hyClass : y.classId = classId)
    (hyCand : olympiadHeroCandidate p y = true)
    (hNe : y ≠ x)
    (hPts : x.points = y.points)
    (hMatches : x.matchCount = y.matchCount) :
    olympiadHeroTop p entries classId x = false := by
  cases hTrue : olympiadHeroTop p entries classId x with
  | false => rfl
  | true =>
    unfold olympiadHeroTop at hTrue
    have hAll := (Bool.and_eq_true _ _).mp hTrue |>.2
    have hY := List.all_eq_true.mp hAll y hyMem
    have hOut : heroOutranks x y = true := by
      simp [hyClass, hyCand, hNe] at hY
      exact hY
    unfold heroOutranks at hOut
    have := of_decide_eq_true hOut
    omega

/-! ### Concrete positive and negative transition lemmas -/

def sampleContestantA : OlyContestant :=
  { charId := 1, classId := 88, level := 76, noblesse := true, thirdClass := true,
    mainClass := true, points := 18, previousPoints := 0, matchCount := 0,
    wins := 0, losses := 0, phase := .idle }

def sampleContestantB : OlyContestant :=
  { charId := 2, classId := 88, level := 76, noblesse := true, thirdClass := true,
    mainClass := true, points := 15, previousPoints := 0, matchCount := 0,
    wins := 0, losses := 0, phase := .idle }

def sampleNonNoblesse : OlyContestant :=
  { sampleContestantA with noblesse := false }

/-- Abstract balance ceiling for the FSM (distinct from `olympiadExchangeCapPoints = 2000`). -/
def sampleInitState : OlyState :=
  { period := 1, windowOpen := true, maxPoints := 10000, matchActive := false,
    a := sampleContestantA, b := sampleContestantB }

theorem sample_full_match_trace_positive :
    let s1 := olyStepTotal olympiadDefaultParams sampleInitState (.register true)
    let s2 := olyStepTotal olympiadDefaultParams s1 (.register false)
    let s3 := olyStepTotal olympiadDefaultParams s2 .matchStart
    let s4 := olyStepTotal olympiadDefaultParams s3 (.matchFinish true)
    s3.matchActive = true ∧
      s4.matchActive = false ∧
      s4.a.points = 23 ∧
      s4.b.points = 10 ∧
      s4.a.wins = 1 ∧
      s4.b.losses = 1 := by
  decide

theorem sample_register_non_noblesse_rejected :
    olyStep olympiadDefaultParams
      { sampleInitState with a := sampleNonNoblesse } (.register true) = none := by
  decide

theorem sample_register_double_rejected :
    let s1 := olyStepTotal olympiadDefaultParams sampleInitState (.register true)
    olyStep olympiadDefaultParams s1 (.register true) = none := by
  decide

theorem sample_register_window_closed_rejected :
    olyStep olympiadDefaultParams
      { sampleInitState with windowOpen := false } (.register true) = none := by
  decide

theorem sample_matchStart_single_registered_rejected :
    let s1 := olyStepTotal olympiadDefaultParams sampleInitState (.register true)
    olyStep olympiadDefaultParams s1 .matchStart = none := by
  decide

theorem sample_withdraw_registered_zero_penalty :
    let s1 := olyStepTotal olympiadDefaultParams sampleInitState (.register true)
    let s2 := olyStepTotal olympiadDefaultParams s1 (.withdraw true)
    s2.a.phase = .idle ∧ s2.a.points = 18 := by
  decide

theorem sample_withdraw_inMatch_settles_forfeit :
    let s1 := olyStepTotal olympiadDefaultParams sampleInitState (.register true)
    let s2 := olyStepTotal olympiadDefaultParams s1 (.register false)
    let s3 := olyStepTotal olympiadDefaultParams s2 .matchStart
    let s4 := olyStepTotal olympiadDefaultParams s3 (.withdraw true)
    -- `a` starts at 18, `b` at 15: stakeTransfer 3 15 18 = min 5 6 = 5.
    -- In-match forfeit credits `b` with win + transfer and `a` with loss.
    s4.matchActive = false ∧
      s4.a.phase = .finished ∧ s4.b.phase = .finished ∧
      s4.a.points = 13 ∧ s4.b.points = 20 ∧
      s4.a.matchCount = 1 ∧ s4.b.matchCount = 1 ∧
      s4.a.losses = 1 ∧ s4.b.wins = 1 := by
  decide

theorem canRegister_non_noblesse_allowed_when_disabled :
    let pNoNob : OlympiadParams := { olympiadDefaultParams with requiresNoblesse := false }
    canRegister pNoNob true sampleNonNoblesse = true := by
  decide

theorem sample_returnToIdle_non_finished_rejected :
    olyStep olympiadDefaultParams sampleInitState (.returnToIdle true) = none := by
  decide

def runMatchRound (p : OlympiadParams) (st : OlyState) (aWon : Bool) : OlyState :=
  let s1 := olyStepTotal p st (.register true)
  let s2 := olyStepTotal p s1 (.register false)
  let s3 := olyStepTotal p s2 .matchStart
  let s4 := olyStepTotal p s3 (.matchFinish aWon)
  let s5 := olyStepTotal p s4 (.returnToIdle true)
  olyStepTotal p s5 (.returnToIdle false)

theorem sample_five_matches_hero_eligible :
    let s1 := runMatchRound olympiadDefaultParams sampleInitState true
    let s2 := runMatchRound olympiadDefaultParams s1 false
    let s3 := runMatchRound olympiadDefaultParams s2 true
    let s4 := runMatchRound olympiadDefaultParams s3 false
    let s5 := runMatchRound olympiadDefaultParams s4 true
    s5.period = 1 ∧
      s5.a.phase = .idle ∧ s5.b.phase = .idle ∧
      s5.a.matchCount = olympiadDefaultParams.heroMinMatches ∧
      s5.b.matchCount = olympiadDefaultParams.heroMinMatches ∧
      s5.a.wins = 3 ∧ s5.b.wins = 2 ∧
      olympiadHeroCandidate olympiadDefaultParams s5.a.toEntry = true ∧
      olympiadHeroCandidate olympiadDefaultParams s5.b.toEntry = true ∧
      selectClassHero olympiadDefaultParams [s5.a.toEntry, s5.b.toEntry] 88 = [s5.a.toEntry] := by
  intro s1 s2 s3 s4 s5
  have h1 : s1 = { sampleInitState with
      a := { sampleContestantA with points := 23, matchCount := 1, wins := 1, losses := 0 },
      b := { sampleContestantB with points := 10, matchCount := 1, wins := 0, losses := 1 } } := by
    decide
  have h2 : s2 = { sampleInitState with
      a := { sampleContestantA with points := 20, matchCount := 2, wins := 1, losses := 1 },
      b := { sampleContestantB with points := 13, matchCount := 2, wins := 1, losses := 1 } } := by
    show runMatchRound olympiadDefaultParams s1 false = _
    rw [h1]; decide
  have h3 : s3 = { sampleInitState with
      a := { sampleContestantA with points := 24, matchCount := 3, wins := 2, losses := 1 },
      b := { sampleContestantB with points := 9, matchCount := 3, wins := 1, losses := 2 } } := by
    show runMatchRound olympiadDefaultParams s2 true = _
    rw [h2]; decide
  have h4 : s4 = { sampleInitState with
      a := { sampleContestantA with points := 21, matchCount := 4, wins := 2, losses := 2 },
      b := { sampleContestantB with points := 12, matchCount := 4, wins := 2, losses := 2 } } := by
    show runMatchRound olympiadDefaultParams s3 false = _
    rw [h3]; decide
  have h5 : s5 = { sampleInitState with
      a := { sampleContestantA with points := 25, matchCount := 5, wins := 3, losses := 2 },
      b := { sampleContestantB with points := 8, matchCount := 5, wins := 2, losses := 3 } } := by
    show runMatchRound olympiadDefaultParams s4 true = _
    rw [h4]; decide
  rw [h5]
  decide

theorem sample_resetPeriod_resets_stats :
    let s1 := olyStepTotal olympiadDefaultParams sampleInitState (.register true)
    let s2 := olyStepTotal olympiadDefaultParams s1 (.register false)
    let s3 := olyStepTotal olympiadDefaultParams s2 .matchStart
    let s4 := olyStepTotal olympiadDefaultParams s3 (.matchFinish true)
    let s5 := olyStepTotal olympiadDefaultParams s4 .resetPeriod
    s5.period = 2 ∧ s5.a.previousPoints = 23 ∧ s5.a.points = 0 ∧
      s5.a.matchCount = 0 ∧ s5.a.wins = 0 ∧ s5.a.losses = 0 ∧
      s5.b.previousPoints = 10 ∧ s5.b.points = 0 ∧
      s5.b.matchCount = 0 ∧ s5.b.wins = 0 ∧ s5.b.losses = 0 := by
  decide

theorem sample_period2_grant_and_register :
    let s1 := olyStepTotal olympiadDefaultParams sampleInitState (.register true)
    let s2 := olyStepTotal olympiadDefaultParams s1 (.register false)
    let s3 := olyStepTotal olympiadDefaultParams s2 .matchStart
    let s4 := olyStepTotal olympiadDefaultParams s3 (.matchFinish true)
    let s5 := olyStepTotal olympiadDefaultParams s4 .resetPeriod
    let s6 := olyStepTotal olympiadDefaultParams s5 .grantPeriodPoints
    let s7 := olyStepTotal olympiadDefaultParams s6 (.register true)
    let s8 := olyStepTotal olympiadDefaultParams s7 (.register false)
    s5.period = 2 ∧ s5.a.points = 0 ∧ s5.b.points = 0 ∧
      olyStep olympiadDefaultParams s5 (.register true) = none ∧
      s6.a.points = 18 ∧ s6.b.points = 18 ∧
      s7.a.phase = .registered ∧ s8.b.phase = .registered := by
  decide

theorem sample_hero_selection_unique_and_tie_empty :
    let e1 : OlympiadEntry :=
      { noblesse := true, thirdClass := true, mainClass := true, level := 76,
        classId := 88, points := 30, matchCount := 5, wins := 2 }
    let e2 : OlympiadEntry :=
      { noblesse := true, thirdClass := true, mainClass := true, level := 76,
        classId := 88, points := 25, matchCount := 6, wins := 3 }
    let eTie : OlympiadEntry :=
      { noblesse := true, thirdClass := true, mainClass := true, level := 76,
        classId := 88, points := 30, matchCount := 5, wins := 1 }
    selectClassHero olympiadDefaultParams [e1, e2] 88 = [e1] ∧
      selectClassHero olympiadDefaultParams [e1, eTie] 88 = [] := by
  decide

end C4Spec.Proofs.Olympiad
