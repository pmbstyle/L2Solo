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

theorem olympiadEligible_iff (p : OlympiadParams) (e : OlympiadEntry) :
    olympiadEligible p e = true ↔
      0 < e.level ∧ p.minLevel ≤ e.level ∧ (p.requiresNoblesse → e.noblesse = true) := by
  unfold olympiadEligible; simp only [decide_eq_true_eq]
theorem olympiadEligible_implies_minLevel {p : OlympiadParams} {e : OlympiadEntry}
    (h : olympiadEligible p e = true) : p.minLevel ≤ e.level := by
  rcases (olympiadEligible_iff p e).mp h with ⟨_, hle, _⟩
  exact hle
theorem olympiadEligible_requires_noblesse {p : OlympiadParams} {e : OlympiadEntry}
    (h : olympiadEligible p e = true) (hn : p.requiresNoblesse = true) : e.noblesse = true := by
  rcases (olympiadEligible_iff p e).mp h with ⟨_, _, hnb⟩
  exact hnb hn
theorem olympiadEligible_zero_level (p : OlympiadParams) (e : OlympiadEntry)
    (h : e.level = 0) : olympiadEligible p e = false := by
  unfold olympiadEligible; simp [h]
theorem olympiadPointsFor_win (p : OlympiadParams) :
    olympiadPointsFor p 1 = p.winPoints := by unfold olympiadPointsFor; simp
theorem olympiadPointsFor_draw (p : OlympiadParams) :
    olympiadPointsFor p 0 = p.drawPoints := by unfold olympiadPointsFor; simp
theorem olympiadPointsFor_loss (p : OlympiadParams) (outcome : Nat) (h1 : outcome ≠ 1)
    (h2 : outcome ≠ 0) : olympiadPointsFor p outcome = p.lossPoints := by
  unfold olympiadPointsFor; simp [h1, h2]
theorem olympiadHeroesForClass_subset (p : OlympiadParams) (entries : List OlympiadEntry)
    (classId : Nat) {e : OlympiadEntry}
    (h : e ∈ olympiadHeroesForClass p entries classId) :
    e ∈ entries ∧ e.classId = classId ∧ olympiadEligible p e = true := by
  unfold olympiadHeroesForClass at h
  have hfilter : e ∈ entries.filter (fun e => e.classId = classId && olympiadEligible p e) :=
    List.mem_of_mem_take h
  rw [List.mem_filter] at hfilter
  rcases hfilter with ⟨hme, hp⟩
  simp only [Bool.and_eq_true, decide_eq_true_eq] at hp
  exact ⟨hme, hp.1, hp.2⟩
theorem olympiadHeroesForClass_length_le (p : OlympiadParams) (entries : List OlympiadEntry)
    (classId : Nat) :
    (olympiadHeroesForClass p entries classId).length ≤ p.heroCountPerClass := by
  unfold olympiadHeroesForClass
  exact List.length_take_le p.heroCountPerClass
    (entries.filter (fun e => e.classId = classId && olympiadEligible p e))
theorem olympiadHeroesForClass_length_entries (p : OlympiadParams) (entries : List OlympiadEntry)
    (classId : Nat) :
    (olympiadHeroesForClass p entries classId).length ≤ entries.length := by
  unfold olympiadHeroesForClass
  rw [List.length_take]
  have h2 := List.length_filter_le (fun e => e.classId = classId && olympiadEligible p e) entries
  omega
theorem heroJewelryIds_length : heroJewelryIds.length = 11 := by decide
theorem heroJewelryExempt_iff (itemId : Nat) :
    heroJewelryExemptFromPkDrop itemId = true ↔ 6611 ≤ itemId ∧ itemId ≤ 6621 := by
  unfold heroJewelryExemptFromPkDrop
  simp only [decide_eq_true_eq, heroJewelryIds, List.mem_map, List.mem_range]
  constructor
  · intro h; rcases h with ⟨i, hi, rfl⟩; omega
  · intro h; exact ⟨itemId - 6611, by omega, by omega⟩
theorem heroJewelryExempt_known :
    heroJewelryExemptFromPkDrop 6611 = true ∧ heroJewelryExemptFromPkDrop 6621 = true ∧
    heroJewelryExemptFromPkDrop 6610 = false ∧ heroJewelryExemptFromPkDrop 6622 = false := by decide
theorem heroStatusAtSelection_clears (cycle nextSelectionCycle : Nat) (st : HeroStatus)
    (h : nextSelectionCycle ≤ cycle) :
    (heroStatusAtSelection cycle nextSelectionCycle st).isHero = false ∧
    (heroStatusAtSelection cycle nextSelectionCycle st).heroJewelry = false ∧
    (heroStatusAtSelection cycle nextSelectionCycle st).heroClassId = 0 := by
  unfold heroStatusAtSelection; simp [h]
theorem heroStatusAtSelection_preserves (cycle nextSelectionCycle : Nat) (st : HeroStatus)
    (h : ¬ nextSelectionCycle ≤ cycle) :
    heroStatusAtSelection cycle nextSelectionCycle st = st := by
  unfold heroStatusAtSelection; simp [h]
theorem heroSelection_clears_jewelry (cycle nextSelectionCycle : Nat) (st : HeroStatus)
    (h : nextSelectionCycle ≤ cycle) :
    (heroStatusAtSelection cycle nextSelectionCycle st).heroJewelry = false := by
  exact (heroStatusAtSelection_clears cycle nextSelectionCycle st h).2.1

theorem noblesseDefaultParams_eq : noblesseDefaultParams.minLevel = 76 ∧
    noblesseDefaultParams.requiresThirdClass = true := by decide
theorem noblesseEligible_iff (p : NoblesseParams) (level : Nat) (thirdClass : Bool) :
    noblesseEligible p level thirdClass = true ↔
      p.minLevel ≤ level ∧ (p.requiresThirdClass → thirdClass = true) := by
  unfold noblesseEligible; simp only [decide_eq_true_eq]
theorem noblesseEligible_known :
    noblesseEligible noblesseDefaultParams 76 true = true ∧
    noblesseEligible noblesseDefaultParams 75 true = false ∧
    noblesseEligible noblesseDefaultParams 76 false = false ∧
    noblesseEligible noblesseDefaultParams 77 true = true := by decide
theorem grantNoblesse_iff (p : NoblesseParams) (status : Bool) (level : Nat)
    (thirdClass : Bool) :
    grantNoblesse p status level thirdClass = true ↔
      status = true ∨ noblesseEligible p level thirdClass = true := by
  unfold grantNoblesse; simp [Bool.or_eq_true]
theorem grantNoblesse_persists (p : NoblesseParams) (level : Nat) (thirdClass : Bool) :
    grantNoblesse p true level thirdClass = true := by
  unfold grantNoblesse; simp
theorem grantNoblesse_eligible (p : NoblesseParams) (status : Bool) (level : Nat)
    (thirdClass : Bool) (h : noblesseEligible p level thirdClass = true) :
    grantNoblesse p status level thirdClass = true := by
  rw [grantNoblesse_iff]; exact Or.inr h
theorem grantNoblesse_idempotent (p : NoblesseParams) (status : Bool) (level : Nat)
    (thirdClass : Bool) :
    grantNoblesse p (grantNoblesse p status level thirdClass) level thirdClass =
      grantNoblesse p status level thirdClass := by
  unfold grantNoblesse
  by_cases hs : status = true <;> by_cases he : noblesseEligible p level thirdClass = true <;>
    simp_all
theorem olympiadEligible_noblesse_link (p : OlympiadParams) (e : OlympiadEntry)
    (h : p.requiresNoblesse = true) (he : olympiadEligible p e = true) : e.noblesse = true := by
  exact olympiadEligible_requires_noblesse he h

end C4Spec.Proofs.Social
