import C4Spec.Party
import C4Spec.Proofs.Rewards

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Party

open C4Spec.Party
open C4Spec.Proofs.Rewards

theorem partyBonus_zero : partyBonus 0 = 1 := by
  unfold partyBonus clampPartyCount partyBonusPct
  simp <;> grind

theorem partyBonus_one : partyBonus 1 = 1 := by
  unfold partyBonus clampPartyCount partyBonusPct
  simp <;> grind

theorem partyBonus_two : partyBonus 2 = 13 / 10 := by
  unfold partyBonus clampPartyCount partyBonusPct
  simp <;> grind

theorem partyBonus_three : partyBonus 3 = 139 / 100 := by
  unfold partyBonus clampPartyCount partyBonusPct
  simp <;> grind

theorem partyBonus_four : partyBonus 4 = 3 / 2 := by
  unfold partyBonus clampPartyCount partyBonusPct
  simp <;> grind

theorem partyBonus_five : partyBonus 5 = 77 / 50 := by
  unfold partyBonus clampPartyCount partyBonusPct
  simp <;> grind

theorem partyBonus_six : partyBonus 6 = 79 / 50 := by
  unfold partyBonus clampPartyCount partyBonusPct
  simp <;> grind

theorem partyBonus_seven : partyBonus 7 = 163 / 100 := by
  unfold partyBonus clampPartyCount partyBonusPct
  simp <;> grind

theorem partyBonus_eight : partyBonus 8 = 167 / 100 := by
  unfold partyBonus clampPartyCount partyBonusPct
  simp <;> grind

theorem partyBonus_nine : partyBonus 9 = 171 / 100 := by
  unfold partyBonus clampPartyCount partyBonusPct
  simp <;> grind

theorem clampPartyCount_of_gt_nine {count : Nat} (h : 9 < count) :
    clampPartyCount count = 9 := by
  unfold clampPartyCount
  have h0 : count ≠ 0 := by omega
  have h9 : ¬ count ≤ 9 := by omega
  simp [h0, h9]

theorem partyBonus_of_gt_nine {count : Nat} (h : 9 < count) :
    partyBonus count = 171 / 100 := by
  unfold partyBonus
  rw [clampPartyCount_of_gt_nine h]
  simp [partyBonusPct] <;> grind

theorem clampPartyCount_bounds (count : Nat) :
    1 ≤ clampPartyCount count ∧ clampPartyCount count ≤ 9 := by
  unfold clampPartyCount
  by_cases h0 : count = 0
  · simp [h0]
  · by_cases h9 : count ≤ 9
    · simp [h0, h9] <;> omega
    · simp [h0, h9]

theorem partyBonusPct_step (n : Nat) (h1 : 1 ≤ n) (h8 : n ≤ 8) :
    partyBonusPct n ≤ partyBonusPct (n + 1) := by
  have hcases : n = 1 ∨ n = 2 ∨ n = 3 ∨ n = 4 ∨ n = 5 ∨ n = 6 ∨ n = 7 ∨ n = 8 := by omega
  rcases hcases with rfl | rfl | rfl | rfl | rfl | rfl | rfl | rfl <;>
    simp [partyBonusPct]

theorem partyBonusPct_monotone_aux (a d : Nat) (ha : 1 ≤ a)
    (hd : a + d ≤ 9) : partyBonusPct a ≤ partyBonusPct (a + d) := by
  induction d with
  | zero => simp
  | succ d ih =>
      have h1 : 1 ≤ a + d := by omega
      have h8 : a + d ≤ 8 := by omega
      have hstep := partyBonusPct_step (a + d) h1 h8
      have hle : partyBonusPct a ≤ partyBonusPct (a + d) := ih (by omega)
      exact Nat.le_trans hle hstep

theorem partyBonusPct_monotone {a b : Nat} (ha : 1 ≤ a) (hab : a ≤ b) (hb : b ≤ 9) :
    partyBonusPct a ≤ partyBonusPct b := by
  have hb' : b = a + (b - a) := by omega
  rw [hb']
  exact partyBonusPct_monotone_aux a (b - a) ha (by omega)

theorem clampPartyCount_monotone {a b : Nat} (h : a ≤ b) :
    clampPartyCount a ≤ clampPartyCount b := by
  unfold clampPartyCount
  by_cases ha0 : a = 0
  · subst ha0
    by_cases hb0 : b = 0
    · simp [hb0]
    · by_cases hb9 : b ≤ 9
      · simp [hb0, hb9] <;> omega
      · simp [hb0, hb9]
  · by_cases ha9 : a ≤ 9
    · have hb0 : b ≠ 0 := by omega
      by_cases hb9 : b ≤ 9
      · simp [ha0, ha9, hb0, hb9] <;> omega
      · simp [ha0, ha9, hb0, hb9] <;> omega
    · have hb0 : b ≠ 0 := by omega
      have hb9 : ¬ b ≤ 9 := by omega
      simp [ha0, ha9, hb0, hb9]

theorem partyBonus_monotone {a b : Nat} (h : a ≤ b) :
    partyBonus a ≤ partyBonus b := by
  unfold partyBonus
  have ha := clampPartyCount_bounds a
  have hb := clampPartyCount_bounds b
  have hc : clampPartyCount a ≤ clampPartyCount b :=
    clampPartyCount_monotone h
  have hpct := partyBonusPct_monotone ha.1 hc hb.2
  have hcast : ((partyBonusPct (clampPartyCount a) : Nat) : Rat) ≤
      ((partyBonusPct (clampPartyCount b) : Nat) : Rat) :=
    Rat.natCast_le_natCast.mpr hpct
  rw [Rat.div_def, Rat.div_def]
  have hfrac : (0 : Rat) ≤ (100 : Rat)⁻¹ :=
    Rat.le_of_lt (Rat.inv_pos.mpr (by grind))
  exact Rat.mul_le_mul_of_nonneg_right hcast hfrac

theorem partyBonus_bounds (count : Nat) : 1 ≤ partyBonus count ∧ partyBonus count ≤ 171 / 100 := by
  unfold partyBonus
  have hcl := clampPartyCount_bounds count
  have hcases : clampPartyCount count = 1 ∨ clampPartyCount count = 2 ∨
      clampPartyCount count = 3 ∨ clampPartyCount count = 4 ∨
      clampPartyCount count = 5 ∨ clampPartyCount count = 6 ∨
      clampPartyCount count = 7 ∨ clampPartyCount count = 8 ∨
      clampPartyCount count = 9 := by omega
  rcases hcases with h | h | h | h | h | h | h | h | h <;> rw [h] <;>
    simp [partyBonusPct] <;> grind

theorem partyBonus_pos (count : Nat) : 0 < partyBonus count := by
  have h := (partyBonus_bounds count).1
  grind

theorem partyBonus_ge_nine {count : Nat} (h : 9 ≤ count) :
    partyBonus count = 171 / 100 := by
  unfold partyBonus
  have hcl : clampPartyCount count = 9 := by
    unfold clampPartyCount
    by_cases h9 : count ≤ 9
    · have heq : count = 9 := by omega
      subst heq
      simp
    · have h0 : count ≠ 0 := by omega
      simp [h0, h9]
  rw [hcl]
  simp [partyBonusPct] <;> grind

theorem cutoffFactor_eq_zero_of_ge_ten {n : Nat} (hn : 10 ≤ n) :
    cutoffFactor n = 0 := by
  unfold cutoffFactor
  have h1 : partyBonus n = 171 / 100 := partyBonus_ge_nine (by omega)
  have h2 : partyBonus (n - 1) = 171 / 100 := partyBonus_ge_nine (by omega)
  rw [h1, h2]
  grind

theorem cutoffFactor_le_inv {n : Nat} (hn : 2 ≤ n) :
    cutoffFactor n ≤ 1 / (n : Rat) := by
  by_cases h9 : n ≤ 9
  · have hcases : n = 2 ∨ n = 3 ∨ n = 4 ∨ n = 5 ∨ n = 6 ∨ n = 7 ∨
        n = 8 ∨ n = 9 := by omega
    rcases hcases with rfl | rfl | rfl | rfl | rfl | rfl | rfl | rfl
    · unfold cutoffFactor; rw [partyBonus_two, partyBonus_one]; grind
    · unfold cutoffFactor; rw [partyBonus_three, partyBonus_two]; grind
    · unfold cutoffFactor; rw [partyBonus_four, partyBonus_three]; grind
    · unfold cutoffFactor; rw [partyBonus_five, partyBonus_four]; grind
    · unfold cutoffFactor; rw [partyBonus_six, partyBonus_five]; grind
    · unfold cutoffFactor; rw [partyBonus_seven, partyBonus_six]; grind
    · unfold cutoffFactor; rw [partyBonus_eight, partyBonus_seven]; grind
    · unfold cutoffFactor; rw [partyBonus_nine, partyBonus_eight]; grind
  · have hn10 : 10 ≤ n := by omega
    rw [cutoffFactor_eq_zero_of_ge_ten hn10]
    have hnz : ((n : Nat) : Rat) ≠ 0 := by
      intro h
      have : n = 0 := Rat.natCast_eq_zero_iff.mp h
      omega
    rw [Rat.div_def]
    rw [Rat.one_mul]
    apply Rat.le_of_lt
    rw [Rat.inv_pos]
    exact Rat.natCast_pos.mpr (by omega)

theorem levelWeight_pos (level : Nat) : 0 < levelWeight level := by
  have h : 1 ≤ normalizedLevel level := by
    unfold normalizedLevel
    simp only [Nat.max_def]
    split <;> omega
  unfold levelWeight
  have hsq : 1 ≤ normalizedLevel level * normalizedLevel level := by
    have := Nat.mul_le_mul h h
    simpa using this
  omega

theorem levelWeightAt_pos (levels : List Nat) (index : Nat) :
    0 < levelWeightAt levels index := by
  unfold levelWeightAt
  exact levelWeight_pos _

theorem nat_list_sum_pos (l : List Nat) (hne : l ≠ [])
    (h : ∀ x ∈ l, 0 < x) : 0 < l.sum := by
  cases l with
  | nil => exact absurd rfl hne
  | cons a rest =>
      have ha : 0 < a := h a (by simp)
      simp only [List.sum_cons]
      omega

theorem weightTotal_pos {levels : List Nat} (hlen : 0 < levels.length) :
    0 < weightTotal levels := by
  unfold weightTotal
  have hne : ((List.range levels.length).map (levelWeightAt levels)) ≠ [] := by
    intro hnil
    have hlen0 : ((List.range levels.length).map (levelWeightAt levels)).length = 0 := by
      rw [hnil]
      rfl
    rw [List.length_map, List.length_range] at hlen0
    omega
  exact nat_list_sum_pos _ hne (fun x hx => by
    rcases List.mem_map.mp hx with ⟨i, _, rfl⟩
    exact levelWeightAt_pos levels i)

theorem validMemberIndexes_bounded (levels : List Nat) :
    ∀ i ∈ validMemberIndexes levels, i < levels.length := by
  intro i hi
  unfold validMemberIndexes at hi
  by_cases hlen : levels.length < 2
  · rw [if_pos hlen] at hi
    exact List.mem_range.mp hi
  · rw [if_neg hlen] at hi
    exact List.mem_range.mp (List.mem_filter.mp hi).1

theorem validMemberIndexes_sorted (levels : List Nat) :
    List.Pairwise (fun a b : Nat => a < b) (validMemberIndexes levels) := by
  unfold validMemberIndexes
  by_cases hlen : levels.length < 2
  · rw [if_pos hlen]
    exact List.pairwise_lt_range
  · rw [if_neg hlen]
    exact List.Pairwise.filter _ List.pairwise_lt_range

theorem rat_list_sum_nonneg (l : List Rat) (h : ∀ x ∈ l, 0 ≤ x) :
    0 ≤ l.sum := by
  induction l with
  | nil => simp
  | cons a rest ih =>
      simp only [List.sum_cons]
      have ha : 0 ≤ a := h a (by simp)
      have hr : 0 ≤ rest.sum := ih (fun x hx => h x (by simp [hx]))
      exact Rat.add_nonneg ha hr

theorem rat_list_sum_le_length_mul (l : List Rat) (c : Rat)
    (h : ∀ x ∈ l, x ≤ c) : l.sum ≤ (l.length : Rat) * c := by
  induction l with
  | nil => simp
  | cons a rest ih =>
      have ha : a ≤ c := h a (by simp)
      have hr : rest.sum ≤ (rest.length : Rat) * c :=
        ih (fun x hx => h x (by simp [hx]))
      have hsum : a + rest.sum ≤ c + (rest.length : Rat) * c := by grind
      have hgoal : a + rest.sum ≤ ((rest.length : Rat) + 1) * c := by
        rw [Rat.add_mul, Rat.one_mul]
        grind
      simpa [List.sum_cons, List.length] using hgoal

theorem rat_list_sum_lt_length_mul (l : List Rat) (c : Rat)
    (h : ∀ x ∈ l, x < c) (hne : l ≠ []) :
    l.sum < (l.length : Rat) * c := by
  induction l with
  | nil => exact absurd rfl hne
  | cons a rest ih =>
      have ha : a < c := h a (by simp)
      have hrest_le : rest.sum ≤ (rest.length : Rat) * c :=
        rat_list_sum_le_length_mul rest c
          (fun x hx => Rat.le_of_lt (h x (by simp [hx])))
      have hgoal : a + rest.sum < ((rest.length : Rat) + 1) * c := by
        rw [Rat.add_mul, Rat.one_mul]
        grind
      simpa [List.sum_cons, List.length] using hgoal

theorem rat_list_sum_map_natCast (l : List Nat) :
    (l.map (fun (x : Nat) => (x : Rat))).sum = (l.sum : Rat) := by
  induction l with
  | nil => simp
  | cons a rest ih =>
      simp only [List.map, List.sum_cons, Rat.natCast_add]
      rw [ih]

theorem list_map_cast_eq (f : Nat → Nat) (l : List Nat) :
    (l.map (fun i => (f i : Rat))) =
      (l.map f).map (fun (x : Nat) => (x : Rat)) := by
  induction l with
  | nil => rfl
  | cons a rest ih =>
      simp only [List.map]
      rw [ih]

theorem rat_list_sum_map_div (l : List Nat) (w : Nat → Nat) (T : Rat) :
    (l.map (fun i => (w i : Rat) / T)).sum =
      (l.map (fun i => (w i : Rat))).sum / T := by
  induction l with
  | nil => simp [Rat.div_def]
  | cons a rest ih =>
      simp only [List.map, List.sum_cons]
      rw [ih]
      rw [Rat.div_def, Rat.div_def, Rat.div_def]
      rw [Rat.add_mul]

theorem shares_weights_sum_to_one (levels : List Nat)
    (hT : validWeightTotal levels ≠ 0) :
    ((validMemberIndexes levels).map (fun i => shareWeight levels i)).sum = 1 := by
  have hdiv := rat_list_sum_map_div (validMemberIndexes levels) (levelWeightAt levels)
    ((validWeightTotal levels : Nat) : Rat)
  have hnum : ((validMemberIndexes levels).map
        (fun i => (levelWeightAt levels i : Rat))).sum =
      ((validWeightTotal levels : Nat) : Rat) := by
    unfold validWeightTotal
    rw [list_map_cast_eq (levelWeightAt levels) (validMemberIndexes levels)]
    exact rat_list_sum_map_natCast ((validMemberIndexes levels).map (levelWeightAt levels))
  have hzero : ((validWeightTotal levels : Nat) : Rat) ≠ 0 := by
    intro h
    exact hT (Rat.natCast_eq_zero_iff.mp h)
  unfold shareWeight
  rw [hdiv, hnum, Rat.div_def]
  exact Rat.mul_inv_cancel _ hzero

theorem validMemberIndexes_nonempty {levels : List Nat} (hne : levels ≠ []) :
    validMemberIndexes levels ≠ [] := by
  have hlenpos : 0 < levels.length := by
    cases levels with
    | nil => exact absurd rfl hne
    | cons a rest => simp
  by_cases hlt2 : levels.length < 2
  · unfold validMemberIndexes
    rw [if_pos hlt2]
    have hlen1 : levels.length = 1 := by omega
    rw [hlen1]
    simp
  · have hn2 : 2 ≤ levels.length := by omega
    unfold validMemberIndexes
    rw [if_neg hlt2]
    by_cases hV : (List.range levels.length).filter
        (fun i => decide (validCutoff levels ≤ (levelWeightAt levels i : Rat))) = []
    · exfalso
      have hnot := List.filter_eq_nil_iff.mp hV
      have hall : ∀ i, i < levels.length →
          (levelWeightAt levels i : Rat) < validCutoff levels := by
        intro i hi
        have hir : i ∈ List.range levels.length := List.mem_range.mpr hi
        have hp := hnot i hir
        have hnp : ¬ validCutoff levels ≤ (levelWeightAt levels i : Rat) := by
          intro hge
          exact hp (decide_eq_true_iff.mpr hge)
        exact Rat.not_le.mp hnp
      let L : List Rat := ((List.range levels.length).map (levelWeightAt levels)).map
        (fun (x : Nat) => (x : Rat))
      have hLne : L ≠ [] := by
        intro hnil
        have hlen0 : L.length = 0 := by rw [hnil]; rfl
        have hLlen : L.length = levels.length := by
          simp [L, List.length_map]
        omega
      have hallL : ∀ x ∈ L, x < validCutoff levels := by
        intro x hx
        rcases List.mem_map.mp hx with ⟨y, hy, rfl⟩
        rcases List.mem_map.mp hy with ⟨i, hi, rfl⟩
        exact hall i (List.mem_range.mp hi)
      have hstrict := rat_list_sum_lt_length_mul L (validCutoff levels) hallL hLne
      have hLsum : L.sum = (weightTotal levels : Rat) := by
        simp only [L]
        exact rat_list_sum_map_natCast ((List.range levels.length).map (levelWeightAt levels))
      have hLlen : L.length = levels.length := by
        simp [L, List.length_map]
      have hstrict' : (weightTotal levels : Rat) <
          (levels.length : Rat) * validCutoff levels := by
        rw [← hLsum]
        simpa [hLlen] using hstrict
      have hfac := cutoffFactor_le_inv (n := levels.length) hn2
      have hWnonneg : (0 : Rat) ≤ (weightTotal levels : Rat) := by grind
      have hnnonneg : (0 : Rat) ≤ (levels.length : Rat) := by grind
      have hWmul : (weightTotal levels : Rat) * cutoffFactor levels.length ≤
          (weightTotal levels : Rat) * (1 / (levels.length : Rat)) :=
        Rat.mul_le_mul_of_nonneg_left hfac hWnonneg
      have hnmul :
          (levels.length : Rat) * ((weightTotal levels : Rat) *
            cutoffFactor levels.length) ≤
          (levels.length : Rat) * ((weightTotal levels : Rat) *
            (1 / (levels.length : Rat))) :=
        Rat.mul_le_mul_of_nonneg_left hWmul hnnonneg
      have hneq : (levels.length : Rat) ≠ 0 := by
        intro hzero
        have h0 : levels.length = 0 := Rat.natCast_eq_zero_iff.mp hzero
        omega
      have hsimpl :
          (levels.length : Rat) * ((weightTotal levels : Rat) *
            (1 / (levels.length : Rat))) = (weightTotal levels : Rat) := by
        rw [Rat.div_def, Rat.one_mul]
        rw [← Rat.mul_assoc]
        rw [Rat.mul_comm (levels.length : Rat) (weightTotal levels : Rat)]
        rw [Rat.mul_assoc, Rat.mul_inv_cancel _ hneq, Rat.mul_one]
      rw [hsimpl] at hnmul
      unfold validCutoff at hstrict'
      grind
    · exact hV

theorem validCount_pos {levels : List Nat} (hne : levels ≠ []) :
    0 < validCount levels := by
  unfold validCount
  have hV := validMemberIndexes_nonempty hne
  obtain ⟨x, hx⟩ := List.exists_mem_of_ne_nil _ hV
  exact List.length_pos_iff_exists_mem.mpr ⟨x, hx⟩

theorem validWeightTotal_pos {levels : List Nat} (hne : levels ≠ []) :
    0 < validWeightTotal levels := by
  unfold validWeightTotal
  have hlen : 0 < ((validMemberIndexes levels).map (levelWeightAt levels)).length := by
    rw [List.length_map]
    exact validCount_pos hne
  have hneL : ((validMemberIndexes levels).map (levelWeightAt levels)) ≠ [] := by
    intro hnil
    have h0 : ((validMemberIndexes levels).map (levelWeightAt levels)).length = 0 := by
      rw [hnil]
      rfl
    omega
  exact nat_list_sum_pos _ hneL (fun x hx => by
    rcases List.mem_map.mp hx with ⟨i, _, rfl⟩
    exact levelWeightAt_pos levels i)

theorem shareWeight_pos {levels : List Nat} (hne : levels ≠ []) (index : Nat) :
    0 < shareWeight levels index := by
  unfold shareWeight
  have hw : (0 : Rat) < (levelWeightAt levels index : Rat) :=
    Rat.natCast_pos.mpr (levelWeightAt_pos levels index)
  have ht : (0 : Rat) < (validWeightTotal levels : Rat) :=
    Rat.natCast_pos.mpr (validWeightTotal_pos hne)
  rw [Rat.div_def]
  exact Rat.mul_pos hw (Rat.inv_pos.mpr ht)

theorem shareWeight_nonneg {levels : List Nat} (hne : levels ≠ []) (index : Nat) :
    0 ≤ shareWeight levels index :=
  Rat.le_of_lt (shareWeight_pos hne index)

theorem rawShare_nonneg {levels : List Nat} {baseExp : Rat} (hne : levels ≠ [])
    (hbase : 0 ≤ baseExp) (index : Nat) :
    0 ≤ rawShare levels baseExp index := by
  unfold rawShare
  have hbonus : 0 < validBonus levels := by
    unfold validBonus
    exact partyBonus_pos _
  have hw : 0 ≤ shareWeight levels index := shareWeight_nonneg hne index
  apply Rat.mul_nonneg _ hw
  exact Rat.mul_nonneg hbase (Rat.le_of_lt hbonus)

theorem rat_list_sum_map_mul_left (l : List Nat) (c : Rat) (f : Nat → Rat) :
    (l.map (fun i => c * f i)).sum = c * (l.map f).sum := by
  induction l with
  | nil => simp
  | cons a rest ih =>
      simp only [List.map, List.sum_cons]
      rw [ih, Rat.mul_add]

theorem sum_rawShares (levels : List Nat) (baseExp : Rat) :
    ((validMemberIndexes levels).map (fun i => rawShare levels baseExp i)).sum =
      baseExp * validBonus levels *
        ((validMemberIndexes levels).map (fun i => shareWeight levels i)).sum := by
  unfold rawShare
  exact rat_list_sum_map_mul_left _ (baseExp * validBonus levels)
    (fun i => shareWeight levels i)

theorem sum_rawShares_eq (levels : List Nat) (baseExp : Rat)
    (hT : validWeightTotal levels ≠ 0) :
    ((validMemberIndexes levels).map (fun i => rawShare levels baseExp i)).sum =
      baseExp * validBonus levels := by
  rw [sum_rawShares, shares_weights_sum_to_one levels hT, Rat.mul_one]

theorem sum_rawShares_eq_of_nonempty {levels : List Nat} (hne : levels ≠ [])
    (baseExp : Rat) :
    ((validMemberIndexes levels).map (fun i => rawShare levels baseExp i)).sum =
      baseExp * validBonus levels := by
  apply sum_rawShares_eq
  have hpos := validWeightTotal_pos hne
  omega

theorem roundedShare_nonneg (levels : List Nat) (baseExp : Rat) (index : Nat) :
    0 ≤ roundedShare levels baseExp index :=
  Nat.zero_le _

theorem roundedShare_spec {levels : List Nat} {baseExp : Rat} {index : Nat}
    (hraw : 0 ≤ rawShare levels baseExp index) :
    rawShare levels baseExp index - 1 / 2 <
        (roundedShare levels baseExp index : Rat) ∧
      (roundedShare levels baseExp index : Rat) ≤
        rawShare levels baseExp index + 1 / 2 := by
  unfold roundedShare
  have hs := roundHalfUpClamped_spec_of_nonneg hraw
  constructor <;> grind

-- ## Party reward scope (`party.group_scope`)

theorem rewardScopeLevels_eq (party channel : List Nat) :
    rewardScopeLevels party channel = party := rfl

theorem scope_validMemberIndexes_eq (party channel : List Nat) :
    scopeValidMemberIndexes party channel = validMemberIndexes party := rfl

theorem scope_validCount_eq (party channel : List Nat) :
    scopeValidCount party channel = validCount party := rfl

theorem scope_validBonus_eq (party channel : List Nat) :
    scopeValidBonus party channel = validBonus party := rfl

theorem scope_validWeightTotal_eq (party channel : List Nat) :
    scopeValidWeightTotal party channel = validWeightTotal party := rfl

theorem scope_rawShare_eq (party channel : List Nat) (baseExp : Rat) (index : Nat) :
    scopeRawShare party channel baseExp index = rawShare party baseExp index := rfl

theorem scope_roundedShare_eq (party channel : List Nat) (baseExp : Rat) (index : Nat) :
    scopeRoundedShare party channel baseExp index = roundedShare party baseExp index := rfl

/-- Command-channel members are ignored: any two channel rosters over the same
party produce identical scope indexes, bonus, weights and shares. -/
theorem scope_channel_independent (party channel₁ channel₂ : List Nat) (baseExp : Rat)
    (index : Nat) :
    scopeValidMemberIndexes party channel₁ = scopeValidMemberIndexes party channel₂ ∧
    scopeValidBonus party channel₁ = scopeValidBonus party channel₂ ∧
    scopeValidWeightTotal party channel₁ = scopeValidWeightTotal party channel₂ ∧
    scopeRawShare party channel₁ baseExp index = scopeRawShare party channel₂ baseExp index ∧
    scopeRoundedShare party channel₁ baseExp index = scopeRoundedShare party channel₂ baseExp index :=
  ⟨rfl, rfl, rfl, rfl, rfl⟩

/-- Command-channel entries contribute zero cutoff weight. -/
theorem commandChannelWeight_zero (channel : List Nat) :
    commandChannelWeight channel = 0 := by
  induction channel with
  | nil => rfl
  | cons c rest ih =>
      have h : commandChannelWeight (c :: rest) = 0 + commandChannelWeight rest := rfl
      rw [h, ih]

theorem commandChannelWeight_length (channel : List Nat) :
    (channel.map (fun _ => 0)).length = channel.length := by
  simp

/-- The reward scope never exceeds the attacker party roster: eligible members
are a subset of party positions. -/
theorem validCount_le_length (levels : List Nat) : validCount levels ≤ levels.length := by
  unfold validCount validMemberIndexes
  by_cases h : levels.length < 2
  · simp [h]
  · simp only [h, if_false]
    have h1 := List.length_filter_le (fun i => decide (validCutoff levels ≤ (levelWeightAt levels i : Rat)))
      (List.range levels.length)
    have h2 : (List.range levels.length).length = levels.length := by simp
    omega

theorem scopeValidCount_le_partyLength (party channel : List Nat) :
    scopeValidCount party channel ≤ party.length := by
  rw [scope_validCount_eq]
  exact validCount_le_length party

theorem scopeValidCount_le_nine {party channel : List Nat} (h : party.length ≤ 9) :
    scopeValidCount party channel ≤ 9 := by
  have := scopeValidCount_le_partyLength party channel
  omega

theorem clampPartyCount_le_nine (count : Nat) : clampPartyCount count ≤ 9 := by
  unfold clampPartyCount
  by_cases h0 : count = 0
  · simp [h0]
  · by_cases h9 : count ≤ 9
    · simp [h0, h9] <;> omega
    · simp [h0, h9]

theorem clampPartyCount_pos (count : Nat) : 1 ≤ clampPartyCount count := by
  unfold clampPartyCount
  by_cases h0 : count = 0
  · simp [h0]
  · by_cases h9 : count ≤ 9
    · simp [h0, h9]; omega
    · simp [h0, h9]

/-- The party bonus is capped at the nine-member value `1.71`. -/
theorem partyBonus_le_cap (count : Nat) : partyBonus count ≤ 171 / 100 := by
  unfold partyBonus
  have h1 : partyBonusPct (clampPartyCount count) ≤ partyBonusPct 9 :=
    partyBonusPct_monotone (clampPartyCount_pos count) (clampPartyCount_le_nine count) (by decide)
  have h2 : partyBonusPct 9 = 171 := rfl
  rw [h2] at h1
  have h3 : (partyBonusPct (clampPartyCount count) : Rat) ≤ 171 := by
    exact_mod_cast h1
  grind

theorem scopeValidBonus_le_cap (party channel : List Nat) :
    scopeValidBonus party channel ≤ 171 / 100 := by
  unfold scopeValidBonus validBonus
  exact partyBonus_le_cap _

/-- Nine eligible members produce the full `1.71` bonus; additional roster
entries clamp to the same value. -/
theorem scopeValidBonus_eq_of_nine {party channel : List Nat}
    (h : scopeValidCount party channel = 9) :
    scopeValidBonus party channel = 171 / 100 := by
  change partyBonus (scopeValidCount party channel) = 171 / 100
  rw [h]
  exact partyBonus_nine

theorem partyBonus_ten_clamped : partyBonus 10 = 171 / 100 := by
  unfold partyBonus clampPartyCount partyBonusPct
  rfl

/-- Raid-boss kills use the ordinary attackable-kill party pipeline: the
pipeline inputs are identical for both NPC kinds. -/
theorem raidBoss_uses_party_pipeline (party channel : List Nat) (baseExp : Rat)
    (index : Nat) :
    rewardPipelineLevels .raidBoss party channel =
      rewardPipelineLevels .ordinary party channel ∧
    roundedShare (rewardPipelineLevels .raidBoss party channel) baseExp index =
      scopeRoundedShare party channel baseExp index := by
  exact ⟨rfl, rfl⟩

/-- Raw scope shares conserve the distributed reward: they sum to
`baseExp * bonus` for a non-empty party. -/
theorem scope_sum_rawShares_eq {party channel : List Nat} (hne : party ≠ [])
    (baseExp : Rat) :
    ((scopeValidMemberIndexes party channel).map
      (fun i => scopeRawShare party channel baseExp i)).sum =
      baseExp * scopeValidBonus party channel := by
  rw [scope_validBonus_eq]
  have hne' : rewardScopeLevels party channel ≠ [] := by
    simpa [rewardScopeLevels] using hne
  have := sum_rawShares_eq_of_nonempty hne' baseExp
  simpa [scopeRawShare, scopeValidMemberIndexes, rewardScopeLevels] using this

-- Valid-member cutoff characterization (audit M5 fix for exp.party_valid_cutoff)
theorem validMemberIndexes_mem_iff (levels : List Nat) (i : Nat) :
    i ∈ validMemberIndexes levels ↔
      i < levels.length ∧
        (levels.length < 2 ∨ validCutoff levels ≤ (levelWeightAt levels i : Rat)) := by
  unfold validMemberIndexes
  by_cases h : levels.length < 2
  · simp [h]
  · simp [h, List.mem_filter, List.mem_range]

theorem validCutoff_eq (levels : List Nat) :
    validCutoff levels = (weightTotal levels : Rat) * cutoffFactor levels.length := rfl

theorem validMemberIndexes_length_le (levels : List Nat) :
    (validMemberIndexes levels).length ≤ levels.length := validCount_le_length levels

end C4Spec.Proofs.Party
