import C4Spec.Social
import C4Spec.SevenSigns

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Social

open C4Spec.Social

/-! ## Alliance management proofs -/

theorem allianceFormOk_iff (p : AllianceParams) (leader : Nat) (members : List Nat) :
    allianceFormOk p leader members = true ↔
      2 ≤ p.maxClans ∧ 2 ≤ members.length ∧ members.length ≤ p.maxClans ∧
      leader ≠ 0 ∧ members.Nodup ∧ members.contains leader = true ∧
      members.all (fun c => c ≠ 0) = true := by
  unfold allianceFormOk
  simp [Bool.and_eq_true, decide_eq_true_eq, and_assoc]
theorem allianceForm_some_iff (p : AllianceParams) (leader : Nat) (members : List Nat)
    (st : AllianceState) :
    allianceForm p leader members = some st ↔
      allianceFormOk p leader members = true ∧
      st = { members := members, leaderClanId := leader, crestId := 0, dissolved := false } := by
  unfold allianceForm
  by_cases h : allianceFormOk p leader members = true
  · simp [h, eq_comm]
  · simp [h]
theorem allianceForm_cap_bounds {p : AllianceParams} {leader : Nat} {members : List Nat}
    {st : AllianceState} (h : allianceForm p leader members = some st) :
    2 ≤ p.maxClans ∧ 2 ≤ st.members.length ∧ st.members.length ≤ p.maxClans ∧
      2 ≤ st.members.length := by
  rcases (allianceForm_some_iff p leader members st).mp h with ⟨hok, rfl⟩
  rcases (allianceFormOk_iff p leader members).mp hok with ⟨hcap, hlen, hle, _⟩
  exact ⟨hcap, hlen, hle, hlen⟩
theorem allianceForm_leader_member {p : AllianceParams} {leader : Nat} {members : List Nat}
    {st : AllianceState} (h : allianceForm p leader members = some st) :
    st.members.contains st.leaderClanId = true := by
  rcases (allianceForm_some_iff p leader members st).mp h with ⟨hok, rfl⟩
  exact (allianceFormOk_iff p leader members).mp hok |>.2.2.2.2.2.1

theorem allianceInviteOk_iff (p : AllianceParams) (st : AllianceState) (clan : Nat) :
    allianceInviteOk p st clan = true ↔
      st.dissolved = false ∧ st.members.contains clan = false ∧ clan ≠ 0 ∧
      st.members.length < p.maxClans := by
  unfold allianceInviteOk
  simp [Bool.and_eq_true, decide_eq_true_eq, Bool.not_eq_true', and_assoc]
theorem allianceInvite_none_dissolved (p : AllianceParams) (st : AllianceState) (clan : Nat)
    (h : st.dissolved = true) : allianceInvite p st clan = none := by
  unfold allianceInvite
  have hok : allianceInviteOk p st clan = false := by
    unfold allianceInviteOk; rw [h]; simp
  simp [hok]
theorem allianceInvite_none_duplicate (p : AllianceParams) (st : AllianceState) (clan : Nat)
    (h : st.members.contains clan = true) : allianceInvite p st clan = none := by
  unfold allianceInvite
  have hok : allianceInviteOk p st clan = false := by
    unfold allianceInviteOk; rw [h]; simp
  simp [hok]
theorem allianceInvite_none_zero (p : AllianceParams) (st : AllianceState) :
    allianceInvite p st 0 = none := by
  unfold allianceInvite
  have hok : allianceInviteOk p st 0 = false := by
    unfold allianceInviteOk; simp
  simp [hok]
theorem allianceInvite_none_full (p : AllianceParams) (st : AllianceState) (clan : Nat)
    (h : st.members.length ≥ p.maxClans) : allianceInvite p st clan = none := by
  unfold allianceInvite
  have hok : allianceInviteOk p st clan = false := by
    unfold allianceInviteOk
    have hlt : ¬ (st.members.length < p.maxClans) := by omega
    simp [hlt]
  simp [hok]
theorem allianceInvite_some_iff (p : AllianceParams) (st : AllianceState) (clan : Nat)
    (st' : AllianceState) :
    allianceInvite p st clan = some st' ↔
      allianceInviteOk p st clan = true ∧
      st' = { st with members := st.members ++ [clan] } := by
  unfold allianceInvite
  by_cases h : allianceInviteOk p st clan = true
  · simp [h, eq_comm]
  · simp [h]
theorem allianceInvite_some_mem (p : AllianceParams) (st : AllianceState) (clan : Nat)
    {st' : AllianceState} (h : allianceInvite p st clan = some st') :
    st'.members.contains clan = true := by
  rcases (allianceInvite_some_iff p st clan st').mp h with ⟨_, rfl⟩
  simp [List.contains_iff_mem]
theorem allianceInvite_size_succ (p : AllianceParams) (st : AllianceState) (clan : Nat)
    {st' : AllianceState} (h : allianceInvite p st clan = some st') :
    st'.members.length = st.members.length + 1 := by
  rcases (allianceInvite_some_iff p st clan st').mp h with ⟨_, rfl⟩
  simp
theorem allianceInvite_preserves_cap (p : AllianceParams) (st : AllianceState) (clan : Nat)
    {st' : AllianceState} (h : allianceInvite p st clan = some st')
    (hcap : st.members.length ≤ p.maxClans) : st'.members.length ≤ p.maxClans := by
  rcases (allianceInvite_some_iff p st clan st').mp h with ⟨hok, rfl⟩
  rcases (allianceInviteOk_iff p st clan).mp hok with ⟨_, _, _, hlt⟩
  simp only [List.length_append, List.length_singleton]
  omega
theorem allianceInvite_cap_boundary (p : AllianceParams) (st : AllianceState) (clan : Nat)
    (h : st.members.length = p.maxClans) : allianceInvite p st clan = none := by
  apply allianceInvite_none_full p st clan
  omega
theorem allianceInvite_preserves_leader (p : AllianceParams) (st : AllianceState) (clan : Nat)
    {st' : AllianceState} (h : allianceInvite p st clan = some st') :
    st'.leaderClanId = st.leaderClanId := by
  rcases (allianceInvite_some_iff p st clan st').mp h with ⟨_, rfl⟩
  rfl

theorem allianceLeave_removes (st : AllianceState) (clan : Nat) :
    (allianceLeave st clan).members.contains clan = false := by
  unfold allianceLeave
  simp [List.contains_iff_mem, List.mem_filter]
theorem allianceLeave_size_le (st : AllianceState) (clan : Nat) :
    (allianceLeave st clan).members.length ≤ st.members.length := by
  unfold allianceLeave
  exact List.length_filter_le _ _
theorem allianceLeave_preserves_other (st : AllianceState) (clan x : Nat) (h : x ≠ clan)
    (hx : x ∈ st.members) : x ∈ (allianceLeave st clan).members := by
  unfold allianceLeave
  exact List.mem_filter.mpr ⟨hx, by simpa using h⟩
theorem allianceLeave_leader_removed (st : AllianceState) :
    (allianceLeave st st.leaderClanId).members.contains st.leaderClanId = false := by
  apply allianceLeave_removes

theorem allianceDissolve_empties (st : AllianceState) :
    (allianceDissolve st).members = [] := rfl
theorem allianceDissolve_dissolved (st : AllianceState) :
    (allianceDissolve st).dissolved = true := rfl
theorem allianceDissolve_size_zero (st : AllianceState) :
    (allianceDissolve st).members.length = 0 := rfl
theorem allianceDissolve_clears_crest (st : AllianceState) :
    (allianceDissolve st).crestId = st.crestId := rfl

theorem allianceForm_below_two_none {p : AllianceParams} {leader : Nat} {members : List Nat}
    (h : p.maxClans < 2) : allianceForm p leader members = none := by
  unfold allianceForm
  have hok : allianceFormOk p leader members = false := by
    unfold allianceFormOk
    have h1 : ¬ (2 ≤ p.maxClans) := by omega
    simp [h1]
  simp [hok]

theorem allianceFormOk_mono_cap {p q : AllianceParams} (h : p.maxClans ≤ q.maxClans)
    {leader : Nat} {members : List Nat} (hok : allianceFormOk p leader members = true) :
    allianceFormOk q leader members = true := by
  rw [allianceFormOk_iff] at hok ⊢
  rcases hok with ⟨h2, hlen, hle, hlead, hnodup, hmem, hnz⟩
  exact ⟨by omega, hlen, by omega, hlead, hnodup, hmem, hnz⟩

theorem allianceInviteOk_mono_cap {p q : AllianceParams} (h : p.maxClans ≤ q.maxClans)
    {st : AllianceState} {clan : Nat} (hok : allianceInviteOk p st clan = true) :
    allianceInviteOk q st clan = true := by
  rw [allianceInviteOk_iff] at hok ⊢
  rcases hok with ⟨hdis, hnot, hnz, hlt⟩
  exact ⟨hdis, hnot, hnz, by omega⟩

theorem allianceForm_candidate_caps :
    allianceFormOk { maxClans := 3 } 1 [1, 2, 3] = true ∧
    allianceFormOk { maxClans := 5 } 1 [1, 2, 3, 4, 5] = true ∧
    allianceFormOk { maxClans := 12 } 1 ((List.range 12).map (fun i => i + 1)) = true ∧
    allianceFormOk { maxClans := 3 } 1 [1, 2, 3, 4] = false ∧
    allianceFormOk { maxClans := 5 } 1 [1, 2, 3, 4, 5, 6] = false := by decide

/-! ## DEC-16 canonical alliance policy proofs -/

theorem c4AllianceMaxClans_eq : c4AllianceMaxClans = 12 := rfl

theorem c4AllianceParams_maxClans : c4AllianceParams.maxClans = 12 := rfl

theorem c4AllianceMinClanLevel_eq : c4AllianceMinClanLevel = 5 := rfl

theorem c4AllianceCreateAfterDissolveDays_eq : c4AllianceCreateAfterDissolveDays = 10 := rfl

theorem c4AllianceCreateAfterDissolveSec_eq : c4AllianceCreateAfterDissolveSec = 864000 := rfl

theorem c4AllianceCreateAfterDissolveSec_eq_days :
    c4AllianceCreateAfterDissolveSec = c4AllianceCreateAfterDissolveDays * 86400 := by decide

theorem c4AllianceOustDismissPenaltyHours_eq : c4AllianceOustDismissPenaltyHours = 24 := rfl

theorem c4AllianceOustDismissPenaltySec_eq : c4AllianceOustDismissPenaltySec = 86400 := rfl

theorem c4AllianceOustDismissPenaltySec_eq_hours :
    c4AllianceOustDismissPenaltySec = c4AllianceOustDismissPenaltyHours * 3600 := by decide

theorem allianceCreationLevelOk_iff (clanLevel : Nat) :
    allianceCreationLevelOk clanLevel = true ↔ c4AllianceMinClanLevel ≤ clanLevel := by
  unfold allianceCreationLevelOk; simp [decide_eq_true_eq]

theorem allianceCreationLevelOk_known :
    allianceCreationLevelOk 5 = true ∧ allianceCreationLevelOk 4 = false := by decide

theorem allianceCreateAfterDissolveOk_iff (dissolvedAt now : Nat) :
    allianceCreateAfterDissolveOk dissolvedAt now = true ↔
      dissolvedAt + c4AllianceCreateAfterDissolveSec ≤ now := by
  unfold allianceCreateAfterDissolveOk; simp [decide_eq_true_eq]

theorem allianceCreateAfterDissolveOk_boundary :
    allianceCreateAfterDissolveOk 1000 (1000 + 864000) = true ∧
      allianceCreateAfterDissolveOk 1000 (1000 + 863999) = false := by decide

theorem allianceOustDismissPenaltyActive_iff (eventAt now : Nat) :
    allianceOustDismissPenaltyActive eventAt now = true ↔
      now < eventAt + c4AllianceOustDismissPenaltySec := by
  unfold allianceOustDismissPenaltyActive; simp [decide_eq_true_eq]

theorem allianceOustDismissPenaltyActive_boundary :
    allianceOustDismissPenaltyActive 1000 (1000 + 86399) = true ∧
      allianceOustDismissPenaltyActive 1000 (1000 + 86400) = false := by decide

theorem c4Alliance_cap12_accepted :
    allianceFormOk c4AllianceParams 1 ((List.range 12).map (fun i => i + 1)) = true := by decide

theorem c4Alliance_cap13_refused :
    allianceForm c4AllianceParams 1 ((List.range 13).map (fun i => i + 1)) = none := by decide

theorem c4Alliance_invite_at_cap_none :
    allianceInvite c4AllianceParams
      { members := (List.range 12).map (fun i => i + 1), leaderClanId := 1, crestId := 0, dissolved := false } 13 = none := by decide

/-! ## Olympiad, hero and Noblesse proofs -/

theorem olympiadDefaultParams_known :
    C4Spec.Social.olympiadDefaultParams.minLevel = 76 ∧
    C4Spec.Social.olympiadDefaultParams.requiresNoblesse = true ∧
    C4Spec.Social.olympiadDefaultParams.requiresThirdClass = true ∧
    C4Spec.Social.olympiadDefaultParams.requiresMainClass = true ∧
    C4Spec.Social.olympiadDefaultParams.requirePositivePoints = true ∧
    C4Spec.Social.olympiadDefaultParams.initialPoints = 18 ∧
    C4Spec.Social.olympiadDefaultParams.weeklyPoints = 3 ∧
    C4Spec.Social.olympiadDefaultParams.weeklyBonusCount = 4 ∧
    C4Spec.Social.olympiadDefaultParams.winTransferDivisor = 3 ∧
    C4Spec.Social.olympiadDefaultParams.heroCountPerClass = 1 ∧
    C4Spec.Social.olympiadDefaultParams.heroDurationMonths = 1 ∧
    C4Spec.Social.olympiadDefaultParams.heroMinMatches = 5 ∧
    C4Spec.Social.olympiadDefaultParams.heroMinWins = 1 ∧
    C4Spec.Social.olympiadDefaultParams.windowStartHourLocal = 20 ∧
    C4Spec.Social.olympiadDefaultParams.windowEndHourLocal = 24 ∧
    C4Spec.Social.olympiadDefaultParams.prepSeconds = 50 ∧
    C4Spec.Social.olympiadDefaultParams.matchSeconds = 180 ∧
    C4Spec.Social.olympiadDefaultParams.exchangeThreshold = 40 ∧
    C4Spec.Social.olympiadDefaultParams.exchangeCapPoints = 2000 ∧
    C4Spec.Social.olympiadDefaultParams.heroStandbyBonusPoints = 100 ∧
    C4Spec.Social.olympiadDefaultParams.classlessBonusPasses = 50 := by decide

theorem olympiadConstants_known :
    olympiadPeriodMonths = 1 ∧ olympiadNominationDayOfMonth = 1 ∧
    olympiadPreNoticeSeconds = 30 ∧ olympiadArenaCount = 22 ∧
    olympiadExchangeThresholdPoints = 40 ∧ olympiadExchangeCapPoints = 2000 ∧
    olympiadGatePassesPerPoint = 1000 ∧ olympiadHeroStandbyBonusPoints = 100 ∧
    olympiadNonClassedBonusGatePasses = 50 := by decide

theorem olympiadEligible_iff (p : OlympiadParams) (e : OlympiadEntry) :
    olympiadEligible p e = true ↔
      (p.requiresNoblesse → e.noblesse = true) ∧
      (p.requiresThirdClass → e.thirdClass = true) ∧
      (p.requiresMainClass → e.mainClass = true) ∧
      (p.requirePositivePoints → 0 < e.points) ∧
      0 < e.level ∧ p.minLevel ≤ e.level := by
  unfold olympiadEligible; simp only [decide_eq_true_eq]
theorem olympiadEligible_implies_minLevel {p : OlympiadParams} {e : OlympiadEntry}
    (h : olympiadEligible p e = true) : p.minLevel ≤ e.level := by
  rcases (olympiadEligible_iff p e).mp h with ⟨_, _, _, _, _, hle⟩
  exact hle
theorem olympiadEligible_requires_noblesse {p : OlympiadParams} {e : OlympiadEntry}
    (h : olympiadEligible p e = true) (hn : p.requiresNoblesse = true) : e.noblesse = true := by
  rcases (olympiadEligible_iff p e).mp h with ⟨hnb, _, _, _, _, _⟩
  exact hnb hn
theorem olympiadEligible_requires_thirdClass {p : OlympiadParams} {e : OlympiadEntry}
    (h : olympiadEligible p e = true) (hn : p.requiresThirdClass = true) : e.thirdClass = true := by
  rcases (olympiadEligible_iff p e).mp h with ⟨_, htc, _, _, _, _⟩
  exact htc hn
theorem olympiadEligible_requires_mainClass {p : OlympiadParams} {e : OlympiadEntry}
    (h : olympiadEligible p e = true) (hn : p.requiresMainClass = true) : e.mainClass = true := by
  rcases (olympiadEligible_iff p e).mp h with ⟨_, _, hmc, _, _, _⟩
  exact hmc hn
theorem olympiadEligible_requires_positive_points {p : OlympiadParams} {e : OlympiadEntry}
    (h : olympiadEligible p e = true) (hn : p.requirePositivePoints = true) : 0 < e.points := by
  rcases (olympiadEligible_iff p e).mp h with ⟨_, _, _, hpp, _, _⟩
  exact hpp hn
theorem olympiadEligible_zero_level (p : OlympiadParams) (e : OlympiadEntry)
    (h : e.level = 0) : olympiadEligible p e = false := by
  unfold olympiadEligible; simp [h]
theorem olympiadEligible_known :
    olympiadEligible olympiadDefaultParams
      { noblesse := true, thirdClass := true, mainClass := true, level := 76, classId := 1, points := 18, matchCount := 5, wins := 1 } = true ∧
    olympiadEligible olympiadDefaultParams
      { noblesse := false, thirdClass := true, mainClass := true, level := 76, classId := 1, points := 18, matchCount := 5, wins := 1 } = false ∧
    olympiadEligible olympiadDefaultParams
      { noblesse := true, thirdClass := false, mainClass := true, level := 76, classId := 1, points := 18, matchCount := 5, wins := 1 } = false ∧
    olympiadEligible olympiadDefaultParams
      { noblesse := true, thirdClass := true, mainClass := false, level := 76, classId := 1, points := 18, matchCount := 5, wins := 1 } = false ∧
    olympiadEligible olympiadDefaultParams
      { noblesse := true, thirdClass := true, mainClass := true, level := 76, classId := 1, points := 0, matchCount := 5, wins := 1 } = false ∧
    olympiadEligible olympiadDefaultParams
      { noblesse := true, thirdClass := true, mainClass := true, level := 75, classId := 1, points := 18, matchCount := 5, wins := 1 } = false := by decide

theorem olympiadWeeklyBonusDays_default :
    olympiadWeeklyBonusDays olympiadDefaultParams = [7, 14, 21, 28] := by decide
theorem olympiadPointsAtDay_default (day : Nat) :
    olympiadPointsAtDay olympiadDefaultParams day = 18 + 3 * min (day / 7) 4 := by
  simp [olympiadPointsAtDay, olympiadDefaultParams]
theorem olympiadPointsAtDay_known :
    olympiadPointsAtDay olympiadDefaultParams 0 = 18 ∧
    olympiadPointsAtDay olympiadDefaultParams 6 = 18 ∧
    olympiadPointsAtDay olympiadDefaultParams 7 = 21 ∧
    olympiadPointsAtDay olympiadDefaultParams 14 = 24 ∧
    olympiadPointsAtDay olympiadDefaultParams 21 = 27 ∧
    olympiadPointsAtDay olympiadDefaultParams 28 = 30 ∧
    olympiadPointsAtDay olympiadDefaultParams 29 = 30 ∧
    olympiadPointsAtDay olympiadDefaultParams 35 = 30 := by decide

theorem olympiadPointTransfer_eq (p : OlympiadParams) (p1 p2 : Nat) :
    olympiadPointTransfer p p1 p2 =
      if p.winTransferDivisor = 0 ∨ min p1 p2 = 0 then 0
      else (min p1 p2 - 1) / p.winTransferDivisor + 1 := rfl
theorem olympiadPointTransfer_comm (p : OlympiadParams) (p1 p2 : Nat) :
    olympiadPointTransfer p p1 p2 = olympiadPointTransfer p p2 p1 := by
  unfold olympiadPointTransfer
  simp only [Nat.min_comm p1 p2]
theorem olympiadPointTransfer_le_winner (p : OlympiadParams) (p1 p2 : Nat) :
    olympiadPointTransfer p p1 p2 ≤ p1 := by
  unfold olympiadPointTransfer
  dsimp only
  split
  · exact Nat.zero_le _
  · have hdiv := Nat.div_le_self (min p1 p2 - 1) p.winTransferDivisor
    omega
theorem olympiadPointTransfer_le_loser (p : OlympiadParams) (p1 p2 : Nat) :
    olympiadPointTransfer p p1 p2 ≤ p2 := by
  unfold olympiadPointTransfer
  dsimp only
  split
  · exact Nat.zero_le _
  · have hdiv := Nat.div_le_self (min p1 p2 - 1) p.winTransferDivisor
    omega
theorem olympiadPointTransfer_known :
    olympiadPointTransfer olympiadDefaultParams 180 90 = 30 ∧
    olympiadPointTransfer olympiadDefaultParams 90 180 = 30 ∧
    olympiadPointTransfer olympiadDefaultParams 2 2 = 1 ∧
    olympiadPointTransfer olympiadDefaultParams 5 2 = 1 ∧
    olympiadPointTransfer olympiadDefaultParams 30 30 = 10 ∧
    olympiadPointTransfer olympiadDefaultParams 29 29 = 10 := by decide
theorem olympiadApplyPointTransfer_known :
    olympiadApplyPointTransfer olympiadDefaultParams 180 90 = (210, 60) ∧
    olympiadApplyPointTransfer olympiadDefaultParams 90 180 = (120, 150) ∧
    olympiadApplyPointTransfer olympiadDefaultParams 2 2 = (3, 1) ∧
    olympiadApplyPointTransfer olympiadDefaultParams 5 2 = (6, 1) := by decide

theorem olympiadWindowOpen_iff (p : OlympiadParams) (minuteOfDay : Nat) :
    olympiadWindowOpen p minuteOfDay = true ↔
      p.windowStartHourLocal * 60 ≤ minuteOfDay ∧
        minuteOfDay < p.windowEndHourLocal * 60 := by
  unfold olympiadWindowOpen; simp only [decide_eq_true_eq]
theorem olympiadWindowOpen_default_known :
    olympiadWindowOpen olympiadDefaultParams 1199 = false ∧
    olympiadWindowOpen olympiadDefaultParams 1200 = true ∧
    olympiadWindowOpen olympiadDefaultParams 1439 = true ∧
    olympiadWindowOpen olympiadDefaultParams 0 = false := by decide

theorem olympiadCanExchange_iff (points : Nat) :
    olympiadCanExchange points = true ↔ olympiadExchangeThresholdPoints < points := by
  unfold olympiadCanExchange; simp only [decide_eq_true_eq]
theorem olympiadExchange_known :
    olympiadCanExchange 40 = false ∧ olympiadCanExchange 41 = true ∧
    olympiadCanExchange 50 = true ∧ olympiadCanExchange 51 = true ∧
    olympiadExchangeCapOk 2000 = true ∧ olympiadExchangeCapOk 2001 = false ∧
    olympiadGatePassesFor 40 = 40000 ∧ olympiadGatePassesFor 41 = 41000 := by decide
theorem olympiadExchangeCapOk_iff (points : Nat) :
    olympiadExchangeCapOk points = true ↔ points ≤ olympiadExchangeCapPoints := by
  unfold olympiadExchangeCapOk; simp only [decide_eq_true_eq]
theorem olympiadExchangeablePoints_le_cap (points : Nat) :
    olympiadExchangeablePoints points ≤ olympiadExchangeCapPoints := by
  unfold olympiadExchangeablePoints
  exact Nat.min_le_right _ _
theorem olympiadExchangeablePoints_eq_of_le {points : Nat}
    (h : points ≤ olympiadExchangeCapPoints) :
    olympiadExchangeablePoints points = points := by
  unfold olympiadExchangeablePoints
  exact Nat.min_eq_left h
theorem olympiadExchangeablePoints_known :
    olympiadExchangeablePoints 40 = 40 ∧
    olympiadExchangeablePoints 2000 = 2000 ∧
    olympiadExchangeablePoints 2001 = 2000 ∧
    olympiadExchangeablePoints 5000 = 2000 ∧
    olympiadExchangeGatePasses 40 = 40000 ∧
    olympiadExchangeGatePasses 2000 = 2000000 ∧
    olympiadExchangeGatePasses 2001 = 2000000 ∧
    olympiadExchangeGatePasses 5000 = 2000000 := by decide

theorem heroDefaultParams_known :
    heroDefaultParams.heroCountPerClass = 1 ∧
    heroDefaultParams.heroDurationMonths = 1 ∧
    heroDefaultParams.heroMinMatches = 5 ∧
    heroDefaultParams.heroMinWins = 1 := by decide

theorem olympiadHeroCandidate_iff (p : OlympiadParams) (e : OlympiadEntry) :
    olympiadHeroCandidate p e = true ↔
      olympiadEligible p e = true ∧
        p.heroMinMatches ≤ e.matchCount ∧ p.heroMinWins ≤ e.wins := by
  unfold olympiadHeroCandidate
  simp [Bool.and_eq_true, decide_eq_true_eq]
theorem olympiadHeroCandidate_known :
    olympiadHeroCandidate olympiadDefaultParams
      { noblesse := true, thirdClass := true, mainClass := true, level := 76, classId := 1, points := 100, matchCount := 5, wins := 1 } = true ∧
    olympiadHeroCandidate olympiadDefaultParams
      { noblesse := true, thirdClass := true, mainClass := true, level := 76, classId := 1, points := 100, matchCount := 4, wins := 1 } = false ∧
    olympiadHeroCandidate olympiadDefaultParams
      { noblesse := true, thirdClass := true, mainClass := true, level := 76, classId := 1, points := 100, matchCount := 5, wins := 0 } = false ∧
    olympiadHeroCandidate olympiadDefaultParams
      { noblesse := true, thirdClass := true, mainClass := true, level := 76, classId := 1, points := 100, matchCount := 6, wins := 1 } = true ∧
    olympiadHeroCandidate olympiadDefaultParams
      { noblesse := true, thirdClass := true, mainClass := true, level := 76, classId := 1, points := 100, matchCount := 6, wins := 2 } = true ∧
    olympiadHeroCandidate olympiadDefaultParams
      { noblesse := false, thirdClass := true, mainClass := true, level := 76, classId := 1, points := 100, matchCount := 6, wins := 1 } = false := by decide

theorem heroOutranks_asymm {a b : OlympiadEntry}
    (h1 : heroOutranks a b = true) (h2 : heroOutranks b a = true) : False := by
  unfold heroOutranks at h1 h2
  simp only [decide_eq_true_eq] at h1 h2
  omega
theorem heroOutranks_irrefl (a : OlympiadEntry) : heroOutranks a a = false := by
  unfold heroOutranks; simp

theorem olympiadHeroTop_facts {p : OlympiadParams} {entries : List OlympiadEntry}
    {classId : Nat} {x : OlympiadEntry}
    (h : olympiadHeroTop p entries classId x = true) :
    x.classId = classId ∧ olympiadHeroCandidate p x = true ∧
      entries.countP (fun e => decide (e = x)) = 1 ∧
      ∀ e ∈ entries,
        (!(decide (e.classId = classId) && olympiadHeroCandidate p e) ||
          decide (e = x) || heroOutranks x e) = true := by
  unfold olympiadHeroTop at h
  simp only [Bool.and_eq_true, List.all_eq_true, decide_eq_true_eq, and_assoc] at h
  rcases h with ⟨hclass, hcand, hcount, hall⟩
  exact ⟨hclass, hcand, hcount, hall⟩

theorem olympiadHeroesForClass_subset (p : OlympiadParams) (entries : List OlympiadEntry)
    (classId : Nat) {e : OlympiadEntry}
    (h : e ∈ olympiadHeroesForClass p entries classId) :
    e ∈ entries ∧ e.classId = classId ∧ olympiadHeroCandidate p e = true := by
  unfold olympiadHeroesForClass at h
  cases hfind : entries.find? (fun e => olympiadHeroTop p entries classId e) with
  | none => simp [hfind] at h
  | some x =>
    have hx : e = x := by simpa [hfind] using h
    subst hx
    have hmem : e ∈ entries := List.mem_of_find?_eq_some hfind
    have htop : olympiadHeroTop p entries classId e = true := List.find?_some hfind
    rcases olympiadHeroTop_facts htop with ⟨hclass, hcand, _, _⟩
    exact ⟨hmem, hclass, hcand⟩
theorem olympiadHeroesForClass_length_le (p : OlympiadParams) (entries : List OlympiadEntry)
    (classId : Nat) :
    (olympiadHeroesForClass p entries classId).length ≤ 1 := by
  unfold olympiadHeroesForClass
  cases entries.find? (fun e => olympiadHeroTop p entries classId e) <;> simp
theorem olympiadHeroesForClass_length_entries (p : OlympiadParams)
    (entries : List OlympiadEntry) (classId : Nat) :
    (olympiadHeroesForClass p entries classId).length ≤ entries.length := by
  unfold olympiadHeroesForClass
  cases hfind : entries.find? (fun e => olympiadHeroTop p entries classId e) with
  | none => simp
  | some x =>
    simp only [List.length_singleton]
    exact List.length_pos_of_mem (List.mem_of_find?_eq_some hfind)
theorem olympiadHeroesForClass_exact_tie_empty (p : OlympiadParams)
    (entries : List OlympiadEntry) (classId : Nat)
    (htie : ∀ e ∈ entries, ∀ f ∈ entries,
      e.classId = classId → f.classId = classId →
      olympiadHeroCandidate p e = true → olympiadHeroCandidate p f = true →
        e.points = f.points ∧ e.matchCount = f.matchCount)
    (hex : ∃ e ∈ entries, ∃ f ∈ entries, e ≠ f ∧
      e.classId = classId ∧ f.classId = classId ∧
      olympiadHeroCandidate p e = true ∧ olympiadHeroCandidate p f = true) :
    olympiadHeroesForClass p entries classId = [] := by
  unfold olympiadHeroesForClass
  cases hfind : entries.find? (fun e => olympiadHeroTop p entries classId e) with
  | none => rfl
  | some z =>
    exfalso
    have hz : z ∈ entries := List.mem_of_find?_eq_some hfind
    have hztop : olympiadHeroTop p entries classId z = true := List.find?_some hfind
    rcases olympiadHeroTop_facts hztop with ⟨hzclass, hzcand, _, hall⟩
    rcases hex with ⟨e, hemem, f, hfmem, hef, heclass, hfclass, hecand, hfcand⟩
    have hchoose : ∃ w ∈ entries, w.classId = classId ∧
        olympiadHeroCandidate p w = true ∧ w ≠ z := by
      by_cases hez : e = z
      · refine ⟨f, hfmem, hfclass, hfcand, ?_⟩
        intro hfz
        exact hef (hez.trans hfz.symm)
      · exact ⟨e, hemem, heclass, hecand, hez⟩
    rcases hchoose with ⟨w, hwmem, hwclass, hwcand, hwne⟩
    have hout : heroOutranks z w = true := by
      have hcond := hall w hwmem
      have hconj : (decide (w.classId = classId) && olympiadHeroCandidate p w) = true := by
        simp [hwclass, hwcand]
      have hwz : decide (w = z) = false := by simp [hwne]
      rw [hconj, hwz] at hcond
      simpa using hcond
    have hties := htie z hz w hwmem hzclass hwclass hzcand hwcand
    unfold heroOutranks at hout
    simp only [decide_eq_true_eq] at hout
    omega
theorem olympiadHeroesForClass_top_tie_empty (p : OlympiadParams)
    (entries : List OlympiadEntry) (classId : Nat) {e f : OlympiadEntry}
    (he : e ∈ entries) (hf : f ∈ entries) (hne : e ≠ f)
    (heclass : e.classId = classId) (hfclass : f.classId = classId)
    (hecand : olympiadHeroCandidate p e = true)
    (hfcand : olympiadHeroCandidate p f = true)
    (hftie : f.points = e.points ∧ f.matchCount = e.matchCount)
    (hetop : ∀ g ∈ entries, g.classId = classId → olympiadHeroCandidate p g = true →
      g.points ≤ e.points ∧ (g.points = e.points → g.matchCount ≤ e.matchCount)) :
    olympiadHeroesForClass p entries classId = [] := by
  unfold olympiadHeroesForClass
  cases hfind : entries.find? (fun e => olympiadHeroTop p entries classId e) with
  | none => rfl
  | some z =>
    exfalso
    have hzmem : z ∈ entries := List.mem_of_find?_eq_some hfind
    have hztop : olympiadHeroTop p entries classId z = true := List.find?_some hfind
    rcases olympiadHeroTop_facts hztop with ⟨hzclass, hzcand, _, hall⟩
    have hrank : ∀ w ∈ entries, w.classId = classId →
        olympiadHeroCandidate p w = true → w ≠ z → heroOutranks z w = true := by
      intro w hw hwclass hwcand hwne
      have hcond := hall w hw
      have hconj : (decide (w.classId = classId) && olympiadHeroCandidate p w) = true := by
        simp [hwclass, hwcand]
      have hwz : decide (w = z) = false := by simp [hwne]
      rw [hconj, hwz] at hcond
      simpa using hcond
    have htop_z := hetop z hzmem hzclass hzcand
    by_cases hze : z = e
    · subst hze
      have hrank_ef := hrank f hf hfclass hfcand (fun h => hne h.symm)
      unfold heroOutranks at hrank_ef
      simp only [decide_eq_true_eq] at hrank_ef
      rcases hftie with ⟨hp, hm⟩
      rcases hrank_ef with hlt | ⟨heq, hlt2⟩ <;> omega
    · have hrank_ez := hrank e he heclass hecand (fun h => hze h.symm)
      unfold heroOutranks at hrank_ez
      simp only [decide_eq_true_eq] at hrank_ez
      rcases htop_z with ⟨hle, hlt⟩
      rcases hrank_ez with hlt1 | ⟨heq, hlt2⟩
      · omega
      · have hm : z.matchCount ≤ e.matchCount := hlt (by omega)
        omega
theorem olympiadHeroesForClass_known :
    olympiadHeroesForClass olympiadDefaultParams
      [ { noblesse := true, thirdClass := true, mainClass := true, level := 75, classId := 1, points := 500, matchCount := 6, wins := 2 },
        { noblesse := true, thirdClass := true, mainClass := true, level := 76, classId := 1, points := 300, matchCount := 6, wins := 1 },
        { noblesse := true, thirdClass := true, mainClass := true, level := 76, classId := 1, points := 250, matchCount := 6, wins := 1 },
        { noblesse := true, thirdClass := true, mainClass := true, level := 76, classId := 2, points := 400, matchCount := 6, wins := 1 } ] 1 =
      [ { noblesse := true, thirdClass := true, mainClass := true, level := 76, classId := 1, points := 300, matchCount := 6, wins := 1 } ] := by decide
theorem olympiadHeroesForClass_tie_known :
    olympiadHeroesForClass olympiadDefaultParams
      [ { noblesse := true, thirdClass := true, mainClass := true, level := 76, classId := 1, points := 300, matchCount := 6, wins := 1 },
        { noblesse := true, thirdClass := true, mainClass := true, level := 76, classId := 1, points := 300, matchCount := 6, wins := 2 },
        { noblesse := true, thirdClass := true, mainClass := true, level := 76, classId := 1, points := 200, matchCount := 6, wins := 3 } ] 1 = [] := by decide

theorem olympiadSeasonReset_winner (r : OlympiadSeasonRow) :
    (olympiadSeasonReset true r).heroType = 1 ∧
    (olympiadSeasonReset true r).heroWinCount = r.heroWinCount + 1 ∧
    (olympiadSeasonReset true r).previousPoint = r.olympiadPoint ∧
    (olympiadSeasonReset true r).olympiadPoint = 0 ∧
    (olympiadSeasonReset true r).matchCount = 0 ∧
    (olympiadSeasonReset true r).olympiadWinCount = 0 ∧
    (olympiadSeasonReset true r).olympiadLoseCount = 0 := by
  simp [olympiadSeasonReset, heroTypeValue, and_assoc]
theorem olympiadSeasonReset_nonwinner (r : OlympiadSeasonRow) :
    (olympiadSeasonReset false r).heroType = 0 ∧
    (olympiadSeasonReset false r).heroWinCount = r.heroWinCount ∧
    (olympiadSeasonReset false r).previousPoint = r.olympiadPoint ∧
    (olympiadSeasonReset false r).olympiadPoint = 0 ∧
    (olympiadSeasonReset false r).matchCount = 0 ∧
    (olympiadSeasonReset false r).olympiadWinCount = 0 ∧
    (olympiadSeasonReset false r).olympiadLoseCount = 0 := by
  simp [olympiadSeasonReset, and_assoc]
theorem olympiadSeasonReset_all_rows_reset (isWinner : Bool) (r : OlympiadSeasonRow) :
    (olympiadSeasonReset isWinner r).previousPoint = r.olympiadPoint ∧
    (olympiadSeasonReset isWinner r).olympiadPoint = 0 ∧
    (olympiadSeasonReset isWinner r).matchCount = 0 ∧
    (olympiadSeasonReset isWinner r).olympiadWinCount = 0 ∧
    (olympiadSeasonReset isWinner r).olympiadLoseCount = 0 := by
  cases isWinner <;> simp [olympiadSeasonReset]

theorem heroAwardedAtSelection_known (cycle classId : Nat) :
    (heroAwardedAtSelection cycle classId).isHero = true ∧
    (heroAwardedAtSelection cycle classId).heroClassId = classId ∧
    (heroAwardedAtSelection cycle classId).heroCycle = cycle ∧
    (heroAwardedAtSelection cycle classId).heroWeaponGranted = true ∧
    (heroAwardedAtSelection cycle classId).standBy = true ∧
    (heroAwardedAtSelection cycle classId).abilitiesActive = false := by
  simp [heroAwardedAtSelection, and_assoc]
theorem activateHeroAtMonument_hero (st : HeroStatus) (h : st.isHero = true) :
    (activateHeroAtMonument st).standBy = false ∧
    (activateHeroAtMonument st).abilitiesActive = true := by
  unfold activateHeroAtMonument; simp [h]
theorem activateHeroAtMonument_nonhero (st : HeroStatus) (h : st.isHero = false) :
    activateHeroAtMonument st = st := by
  unfold activateHeroAtMonument; simp [h]
theorem impoundHeroWeapon_known (st : HeroStatus) :
    (impoundHeroWeapon st).heroWeaponGranted = false ∧
    (impoundHeroWeapon st).abilitiesActive = false ∧
    (impoundHeroWeapon st).standBy = true := by
  simp [impoundHeroWeapon, and_assoc]
theorem heroStatusAtSelection_clears (cycle nextSelectionCycle : Nat) (st : HeroStatus)
    (h : nextSelectionCycle ≤ cycle) :
    (heroStatusAtSelection cycle nextSelectionCycle st).isHero = false ∧
    (heroStatusAtSelection cycle nextSelectionCycle st).heroClassId = 0 ∧
    (heroStatusAtSelection cycle nextSelectionCycle st).heroWeaponGranted = false ∧
    (heroStatusAtSelection cycle nextSelectionCycle st).standBy = true ∧
    (heroStatusAtSelection cycle nextSelectionCycle st).abilitiesActive = false := by
  unfold heroStatusAtSelection; simp [h, and_assoc]
theorem heroStatusAtSelection_preserves (cycle nextSelectionCycle : Nat) (st : HeroStatus)
    (h : ¬ nextSelectionCycle ≤ cycle) :
    heroStatusAtSelection cycle nextSelectionCycle st = st := by
  unfold heroStatusAtSelection; simp [h]
theorem heroSelection_clears_weapon (cycle nextSelectionCycle : Nat) (st : HeroStatus)
    (h : nextSelectionCycle ≤ cycle) :
    (heroStatusAtSelection cycle nextSelectionCycle st).heroWeaponGranted = false := by
  exact (heroStatusAtSelection_clears cycle nextSelectionCycle st h).2.2.1
theorem heroStatusAtSelection_known :
    heroStatusAtSelection 2 3 (heroAwardedAtSelection 2 1) = heroAwardedAtSelection 2 1 ∧
    heroStatusAtSelection 2 2 (heroAwardedAtSelection 2 1) =
      { isHero := false, heroClassId := 0, heroCycle := 2, heroWeaponGranted := false,
        standBy := true, abilitiesActive := false } := by decide

theorem olympiadHeroStandbyBonusEligible_iff (isHero standBy : Bool) :
    olympiadHeroStandbyBonusEligible isHero standBy = true ↔
      isHero = true ∨ standBy = true := by
  unfold olympiadHeroStandbyBonusEligible; simp only [decide_eq_true_eq]
theorem olympiadHeroStandbyBonusActive_iff (promotionEnabled isHero standBy : Bool) :
    olympiadHeroStandbyBonusActive promotionEnabled isHero standBy = true ↔
      promotionEnabled = true ∧ (isHero = true ∨ standBy = true) := by
  unfold olympiadHeroStandbyBonusActive
  simp [Bool.and_eq_true, olympiadHeroStandbyBonusEligible, decide_eq_true_eq]
theorem olympiadHeroStandbyBonusActive_requires_hero_or_standby
    {promotionEnabled isHero standBy : Bool}
    (h : olympiadHeroStandbyBonusActive promotionEnabled isHero standBy = true) :
    isHero = true ∨ standBy = true := by
  rcases (olympiadHeroStandbyBonusActive_iff promotionEnabled isHero standBy).mp h with ⟨_, hst⟩
  exact hst
theorem olympiadHeroStandbyBonusGatePasses_known :
    olympiadHeroStandbyBonusDefaultEnabled = false ∧
    olympiadHeroStandbyBonusGatePasses true true false = 100000 ∧
    olympiadHeroStandbyBonusGatePasses true false true = 100000 ∧
    olympiadHeroStandbyBonusGatePasses true true true = 100000 ∧
    olympiadHeroStandbyBonusGatePasses true false false = 0 ∧
    olympiadHeroStandbyBonusGatePasses false true true = 0 ∧
    olympiadHeroStandbyBonusGatePasses false true false = 0 := by decide
theorem heroStatusStandbyBonusEligible_known :
    heroStatusStandbyBonusEligible (heroAwardedAtSelection 2 1) = true ∧
    heroStatusStandbyBonusEligible
      { isHero := false, heroClassId := 0, heroCycle := 2, heroWeaponGranted := false,
        standBy := false, abilitiesActive := false } = false ∧
    heroStatusStandbyBonusEligible
      (heroStatusAtSelection 2 2 (heroAwardedAtSelection 2 1)) = true := by decide

theorem heroWeaponIds_length : heroWeaponIds.length = 11 := by decide
theorem heroWeaponExempt_iff (itemId : Nat) :
    heroWeaponExemptFromPkDrop itemId = true ↔ 6611 ≤ itemId ∧ itemId ≤ 6621 := by
  unfold heroWeaponExemptFromPkDrop
  simp only [decide_eq_true_eq, heroWeaponIds, List.mem_map, List.mem_range]
  constructor
  · intro h; rcases h with ⟨i, hi, rfl⟩; omega
  · intro h; exact ⟨itemId - 6611, by omega, by omega⟩
theorem heroWeaponExempt_known :
    heroWeaponExemptFromPkDrop 6611 = true ∧ heroWeaponExemptFromPkDrop 6621 = true ∧
    heroWeaponExemptFromPkDrop 6610 = false ∧ heroWeaponExemptFromPkDrop 6622 = false := by decide
theorem heroCircletId_eq : heroCircletId = 6842 := rfl

theorem noblesseSkillIds_eq :
    C4Spec.Social.noblesseSkillIds = [325, 326, 327, 1323, 1324, 1325, 1326, 1327] := rfl
theorem noblesseDefaultParams_eq : noblesseDefaultParams.minLevel = 75 ∧
    noblesseDefaultParams.requiresPathToNoblesse = true ∧
    noblesseDefaultParams.requiresThirdClass = false := by decide
theorem noblesseEligible_iff (p : NoblesseParams) (subclassLevel : Nat)
    (thirdClass : Bool) (pathQuestDone : Bool) :
    noblesseEligible p subclassLevel thirdClass pathQuestDone = true ↔
      p.minLevel ≤ subclassLevel ∧
      (p.requiresPathToNoblesse → pathQuestDone = true) ∧
      (p.requiresThirdClass → thirdClass = true) := by
  unfold noblesseEligible; simp only [decide_eq_true_eq]
theorem noblesseEligible_known :
    noblesseEligible noblesseDefaultParams 75 false true = true ∧
    noblesseEligible noblesseDefaultParams 74 false true = false ∧
    noblesseEligible noblesseDefaultParams 75 false false = false ∧
    noblesseEligible noblesseDefaultParams 75 true true = true ∧
    noblesseEligible { minLevel := 76, requiresPathToNoblesse := true, requiresThirdClass := true } 75 false true = false ∧
    noblesseEligible { minLevel := 76, requiresPathToNoblesse := true, requiresThirdClass := true } 76 true true = true := by decide
theorem grantNoblesse_iff (p : NoblesseParams) (status : Bool) (subclassLevel : Nat)
    (thirdClass : Bool) (pathQuestDone : Bool) :
    grantNoblesse p status subclassLevel thirdClass pathQuestDone = true ↔
      status = true ∨ noblesseEligible p subclassLevel thirdClass pathQuestDone = true := by
  unfold grantNoblesse; simp [Bool.or_eq_true]
theorem grantNoblesse_persists (p : NoblesseParams) (subclassLevel : Nat)
    (thirdClass : Bool) (pathQuestDone : Bool) :
    grantNoblesse p true subclassLevel thirdClass pathQuestDone = true := by
  unfold grantNoblesse; simp
theorem grantNoblesse_eligible (p : NoblesseParams) (status : Bool) (subclassLevel : Nat)
    (thirdClass : Bool) (pathQuestDone : Bool)
    (h : noblesseEligible p subclassLevel thirdClass pathQuestDone = true) :
    grantNoblesse p status subclassLevel thirdClass pathQuestDone = true := by
  rw [grantNoblesse_iff]; exact Or.inr h
theorem grantNoblesse_idempotent (p : NoblesseParams) (status : Bool) (subclassLevel : Nat)
    (thirdClass : Bool) (pathQuestDone : Bool) :
    grantNoblesse p (grantNoblesse p status subclassLevel thirdClass pathQuestDone)
      subclassLevel thirdClass pathQuestDone =
      grantNoblesse p status subclassLevel thirdClass pathQuestDone := by
  unfold grantNoblesse
  by_cases hs : status = true <;>
    by_cases he : noblesseEligible p subclassLevel thirdClass pathQuestDone = true <;>
    simp_all
theorem noblesseEntitled_iff (status : Bool) (entitlement : NoblesseEntitlement) :
    noblesseEntitled status entitlement = true ↔ status = true := by
  unfold noblesseEntitled; simp
theorem noblesseEntitled_known :
    noblesseEntitled false .gatekeeperTeleport = false ∧
    noblesseEntitled false .selfTitle = false ∧
    noblesseEntitled false .monumentRecording = false ∧
    noblesseEntitled false .pvpAttackBonus = false ∧
    noblesseEntitled true .gatekeeperTeleport = true ∧
    noblesseEntitled true .selfTitle = true ∧
    noblesseEntitled true .monumentRecording = true ∧
    noblesseEntitled true .pvpAttackBonus = true := by decide
theorem noblesseAppliesToClasses_iff (status isMainClass isSubclass : Bool) :
    noblesseAppliesToClasses status isMainClass isSubclass = true ↔
      status = true ∧ (isMainClass = true ∨ isSubclass = true) := by
  unfold noblesseAppliesToClasses
  simp [Bool.and_eq_true, Bool.or_eq_true]
theorem noblesseAppliesToClasses_known :
    noblesseAppliesToClasses true true false = true ∧
    noblesseAppliesToClasses true false true = true ∧
    noblesseAppliesToClasses true false false = false ∧
    noblesseAppliesToClasses false true true = false := by decide
theorem noblesseTiaraId_eq : noblesseTiaraId = 7694 := rfl
theorem olympiadEligible_noblesse_link (p : OlympiadParams) (e : OlympiadEntry)
    (h : p.requiresNoblesse = true) (he : olympiadEligible p e = true) : e.noblesse = true := by
  exact olympiadEligible_requires_noblesse he h

/-! ## General Olympiad point, Gate Pass and hero-ranking characterizations
(Goal v14 second wave) -/

theorem olympiadPointsAtDay_eq (p : OlympiadParams) (day : Nat) :
    olympiadPointsAtDay p day =
      p.initialPoints + p.weeklyPoints * min (day / 7) p.weeklyBonusCount := rfl

theorem olympiadPointsAtDay_ge_initial (p : OlympiadParams) (day : Nat) :
    p.initialPoints ≤ olympiadPointsAtDay p day := by
  rw [olympiadPointsAtDay_eq]
  have h := Nat.zero_le (p.weeklyPoints * min (day / 7) p.weeklyBonusCount)
  omega

theorem olympiadPointsAtDay_le_cap (p : OlympiadParams) (day : Nat) :
    olympiadPointsAtDay p day ≤
      p.initialPoints + p.weeklyPoints * p.weeklyBonusCount := by
  rw [olympiadPointsAtDay_eq]
  have hm : min (day / 7) p.weeklyBonusCount ≤ p.weeklyBonusCount :=
    Nat.min_le_right _ _
  have h := Nat.mul_le_mul_left p.weeklyPoints hm
  omega

theorem olympiadPointsAtDay_mono_day (p : OlympiadParams) {d1 d2 : Nat} (h : d1 ≤ d2) :
    olympiadPointsAtDay p d1 ≤ olympiadPointsAtDay p d2 := by
  rw [olympiadPointsAtDay_eq, olympiadPointsAtDay_eq]
  have hdiv : d1 / 7 ≤ d2 / 7 := Nat.div_le_div_right h
  have hmin : min (d1 / 7) p.weeklyBonusCount ≤ min (d2 / 7) p.weeklyBonusCount := by
    by_cases hc : d1 / 7 ≤ p.weeklyBonusCount
    · rw [Nat.min_eq_left hc]
      exact Nat.le_min.mpr ⟨hdiv, hc⟩
    · have hc2 : ¬ d2 / 7 ≤ p.weeklyBonusCount := by omega
      rw [Nat.min_eq_right (by omega), Nat.min_eq_right (by omega)]
      omega
  have hmul := Nat.mul_le_mul_left p.weeklyPoints hmin
  omega

theorem olympiadPointsAtDay_of_lt_seven (p : OlympiadParams) {day : Nat} (h : day < 7) :
    olympiadPointsAtDay p day = p.initialPoints := by
  rw [olympiadPointsAtDay_eq]
  have h0 : day / 7 = 0 := Nat.div_eq_of_lt h
  rw [h0]
  simp

theorem olympiadPointsAtDay_saturates (p : OlympiadParams) {day : Nat}
    (h : p.weeklyBonusCount ≤ day / 7) :
    olympiadPointsAtDay p day =
      p.initialPoints + p.weeklyPoints * p.weeklyBonusCount := by
  rw [olympiadPointsAtDay_eq]
  have hm : min (day / 7) p.weeklyBonusCount = p.weeklyBonusCount :=
    Nat.min_eq_right h
  rw [hm]

theorem olympiadPointsAtDay_week_step (p : OlympiadParams) (day : Nat) :
    olympiadPointsAtDay p (day + 7) =
      p.initialPoints + p.weeklyPoints * min (day / 7 + 1) p.weeklyBonusCount := by
  rw [olympiadPointsAtDay_eq]
  have hdiv : (day + 7) / 7 = day / 7 + 1 := by
    have h := Nat.add_mul_div_left day 1 (by decide : 0 < 7)
    rw [show day + 7 = day + 7 * 1 by rfl]
    exact h
  rw [hdiv]

theorem olympiadApplyPointTransfer_eq (p : OlympiadParams) (winner loser : Nat) :
    olympiadApplyPointTransfer p winner loser =
      (winner + olympiadPointTransfer p winner loser,
        loser - olympiadPointTransfer p winner loser) := rfl

theorem olympiadApplyPointTransfer_fst (p : OlympiadParams) (winner loser : Nat) :
    (olympiadApplyPointTransfer p winner loser).1 =
      winner + olympiadPointTransfer p winner loser := rfl

theorem olympiadApplyPointTransfer_snd (p : OlympiadParams) (winner loser : Nat) :
    (olympiadApplyPointTransfer p winner loser).2 =
      loser - olympiadPointTransfer p winner loser := rfl

theorem olympiadApplyPointTransfer_winner_ge (p : OlympiadParams) (winner loser : Nat) :
    winner ≤ (olympiadApplyPointTransfer p winner loser).1 := by
  rw [olympiadApplyPointTransfer_fst]
  exact Nat.le_add_right _ _

theorem olympiadApplyPointTransfer_loser_le (p : OlympiadParams) (winner loser : Nat) :
    (olympiadApplyPointTransfer p winner loser).2 ≤ loser := by
  rw [olympiadApplyPointTransfer_snd]
  exact Nat.sub_le _ _

theorem olympiadApplyPointTransfer_loser_add_delta (p : OlympiadParams) (winner loser : Nat) :
    (olympiadApplyPointTransfer p winner loser).2 +
      olympiadPointTransfer p winner loser = loser := by
  rw [olympiadApplyPointTransfer_snd]
  exact Nat.sub_add_cancel (olympiadPointTransfer_le_loser p winner loser)

theorem olympiadApplyPointTransfer_total (p : OlympiadParams) (winner loser : Nat) :
    (olympiadApplyPointTransfer p winner loser).1 +
      (olympiadApplyPointTransfer p winner loser).2 = winner + loser := by
  rw [olympiadApplyPointTransfer_fst, olympiadApplyPointTransfer_snd]
  have h := olympiadPointTransfer_le_loser p winner loser
  omega

theorem olympiadApplyPointTransfer_delta_le_winner (p : OlympiadParams) (winner loser : Nat) :
    olympiadPointTransfer p winner loser ≤ winner :=
  olympiadPointTransfer_le_winner p winner loser

theorem olympiadApplyPointTransfer_delta_le_loser (p : OlympiadParams) (winner loser : Nat) :
    olympiadPointTransfer p winner loser ≤ loser :=
  olympiadPointTransfer_le_loser p winner loser

theorem olympiadGatePassesFor_eq (points : Nat) :
    olympiadGatePassesFor points = points * 1000 := by
  simp [olympiadGatePassesFor, olympiadGatePassesPerPoint]

theorem olympiadGatePassesFor_mono {p1 p2 : Nat} (h : p1 ≤ p2) :
    olympiadGatePassesFor p1 ≤ olympiadGatePassesFor p2 := by
  rw [olympiadGatePassesFor_eq, olympiadGatePassesFor_eq]
  exact Nat.mul_le_mul_right 1000 h

theorem olympiadGatePassesFor_pos_iff (points : Nat) :
    0 < olympiadGatePassesFor points ↔ 0 < points := by
  rw [olympiadGatePassesFor_eq]
  omega

theorem olympiadExchangeGatePasses_eq (points : Nat) :
    olympiadExchangeGatePasses points = min points 2000 * 1000 := by
  simp [olympiadExchangeGatePasses, olympiadGatePassesFor, olympiadExchangeablePoints,
    olympiadExchangeCapPoints, olympiadGatePassesPerPoint, olympiadDefaultParams]

theorem olympiadExchangeGatePasses_le_cap (points : Nat) :
    olympiadExchangeGatePasses points ≤ 2000000 := by
  rw [olympiadExchangeGatePasses_eq]
  have hm : min points 2000 ≤ 2000 := Nat.min_le_right _ _
  have hmul := Nat.mul_le_mul_right 1000 hm
  omega

theorem olympiadExchangeGatePasses_of_le {points : Nat} (h : points ≤ 2000) :
    olympiadExchangeGatePasses points = points * 1000 := by
  rw [olympiadExchangeGatePasses_eq]
  have hm : min points 2000 = points := Nat.min_eq_left h
  rw [hm]

theorem olympiadExchangeGatePasses_of_ge {points : Nat} (h : 2000 ≤ points) :
    olympiadExchangeGatePasses points = 2000000 := by
  rw [olympiadExchangeGatePasses_eq]
  have hm : min points 2000 = 2000 := Nat.min_eq_right h
  rw [hm]

theorem olympiadExchangeGatePasses_mono {p1 p2 : Nat} (h : p1 ≤ p2) :
    olympiadExchangeGatePasses p1 ≤ olympiadExchangeGatePasses p2 := by
  rw [olympiadExchangeGatePasses_eq, olympiadExchangeGatePasses_eq]
  have hmin : min p1 2000 ≤ min p2 2000 := by
    by_cases h1 : p1 ≤ 2000
    · rw [Nat.min_eq_left h1]
      exact Nat.le_min.mpr ⟨by omega, h1⟩
    · have h2 : ¬ p2 ≤ 2000 := by omega
      rw [Nat.min_eq_right (by omega), Nat.min_eq_right (by omega)]
      omega
  exact Nat.mul_le_mul_right 1000 hmin

theorem olympiadExchangeGatePasses_pos_iff (points : Nat) :
    0 < olympiadExchangeGatePasses points ↔ 0 < points := by
  rw [olympiadExchangeGatePasses_eq]
  constructor
  · intro h
    by_cases hp : 0 < points
    · exact hp
    · exfalso
      have hp0 : points = 0 := by omega
      rw [hp0] at h
      have h0 : min 0 2000 = 0 := by decide
      rw [h0] at h
      omega
  · intro hp
    have hmin : 1 ≤ min points 2000 := Nat.le_min.mpr ⟨by omega, by decide⟩
    have hm := Nat.mul_le_mul_right 1000 hmin
    omega

theorem heroOutranks_eq_true_iff (a b : OlympiadEntry) :
    heroOutranks a b = true ↔
      b.points < a.points ∨ (b.points = a.points ∧ b.matchCount < a.matchCount) := by
  unfold heroOutranks
  exact decide_eq_true_iff

theorem heroOutranks_eq_false_iff (a b : OlympiadEntry) :
    heroOutranks a b = false ↔
      a.points < b.points ∨ (a.points = b.points ∧ a.matchCount ≤ b.matchCount) := by
  unfold heroOutranks
  rw [decide_eq_false_iff_not]
  omega

theorem heroOutranks_trans {a b c : OlympiadEntry}
    (h1 : heroOutranks a b = true) (h2 : heroOutranks b c = true) :
    heroOutranks a c = true := by
  rw [heroOutranks_eq_true_iff] at h1 h2 ⊢
  omega

theorem heroOutranks_tie_false (a b : OlympiadEntry)
    (hp : a.points = b.points) (hm : a.matchCount = b.matchCount) :
    heroOutranks a b = false ∧ heroOutranks b a = false := by
  rw [heroOutranks_eq_false_iff, heroOutranks_eq_false_iff]
  omega

theorem heroOutranks_total (a b : OlympiadEntry) :
    heroOutranks a b = true ∨ heroOutranks b a = true ∨
      (a.points = b.points ∧ a.matchCount = b.matchCount) := by
  by_cases h1 : b.points < a.points
  · left; rw [heroOutranks_eq_true_iff]; left; exact h1
  · by_cases h2 : a.points < b.points
    · right; left; rw [heroOutranks_eq_true_iff]; left; exact h2
    · have hpeq : a.points = b.points := by omega
      by_cases h3 : b.matchCount < a.matchCount
      · left; rw [heroOutranks_eq_true_iff]; right; exact ⟨hpeq.symm, h3⟩
      · by_cases h4 : a.matchCount < b.matchCount
        · right; left; rw [heroOutranks_eq_true_iff]; right; exact ⟨hpeq, h4⟩
        · right; right; exact ⟨hpeq, by omega⟩

end C4Spec.Proofs.Social
