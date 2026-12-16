import C4Spec.Drops
import C4Spec.Proofs.Rewards

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Drops

open C4Spec.Drops C4Spec.Rewards C4Spec.Proofs.Rewards

/-! Clean-room proofs for the deterministic Deep Blue and spoil rounding rules.
    Every theorem is audited in `C4Spec/CheckAxioms.lean`. -/

theorem deepBlueLevelGap_eq : deepBlueLevelGap = 9 := rfl

theorem deepBluePenaltyPerLevel_eq : deepBluePenaltyPerLevel = 9 := rfl

theorem deepBlueChanceDivisor_eq : deepBlueChanceDivisor = 3 := rfl

theorem minDeepBlueChance_eq : minDeepBlueChance = 1 / 10000 := rfl

theorem highestAttackerLevel_singleton (a : Nat) :
    highestAttackerLevel [a] = a := by
  simp [highestAttackerLevel]

theorem highestAttackerLevel_cons (a : Nat) (l : List Nat) :
    highestAttackerLevel (a :: l) = max a (highestAttackerLevel l) := rfl

theorem highestAttackerLevel_mem_le {a : Nat} {l : List Nat} (h : a ∈ l) :
    a ≤ highestAttackerLevel l := by
  induction l with
  | nil => simp at h
  | cons b t ih =>
      rw [highestAttackerLevel_cons]
      rcases List.mem_cons.mp h with rfl | ht
      · exact Nat.le_max_left _ _
      · exact Nat.le_trans (ih ht) (Nat.le_max_right _ _)

theorem highestAttackerLevel_le_of_all_le {a : Nat} {l : List Nat}
    (hall : ∀ b ∈ l, b ≤ a) : highestAttackerLevel l ≤ a := by
  induction l with
  | nil => simp [highestAttackerLevel]
  | cons b t ih =>
      rw [highestAttackerLevel_cons]
      exact Nat.max_le.mpr
        ⟨hall b (by simp), ih (fun x hx => hall x (List.mem_cons_of_mem b hx))⟩

theorem highestAttackerLevel_eq_of_mem_all_le {a : Nat} {l : List Nat}
    (hmem : a ∈ l) (hall : ∀ b ∈ l, b ≤ a) : highestAttackerLevel l = a :=
  Nat.le_antisymm (highestAttackerLevel_le_of_all_le hall)
    (highestAttackerLevel_mem_le hmem)

theorem highestAttackerLevel_mono {l₁ l₂ : List Nat}
    (h : ∀ a ∈ l₁, a ∈ l₂) :
    highestAttackerLevel l₁ ≤ highestAttackerLevel l₂ := by
  induction l₁ with
  | nil => simp [highestAttackerLevel]
  | cons a t ih =>
      rw [highestAttackerLevel_cons]
      apply Nat.max_le.mpr
      constructor
      · exact highestAttackerLevel_mem_le (h a (by simp))
      · exact ih (fun x hx => h x (List.mem_cons_of_mem a hx))

theorem deepBlueRule_levels_eq {npcLevel h : Nat} {levels : List Nat}
    (hh : highestAttackerLevel levels = h) :
    deepBlueRule npcLevel levels = deepBlueRule npcLevel [h] := by
  unfold deepBlueRule
  rw [hh, highestAttackerLevel_singleton]

theorem deepBlueRule_multi_attacker_eq {npcLevel h : Nat} {levels : List Nat}
    (hmem : h ∈ levels) (hall : ∀ b ∈ levels, b ≤ h) :
    deepBlueRule npcLevel levels = deepBlueRule npcLevel [h] :=
  deepBlueRule_levels_eq (highestAttackerLevel_eq_of_mem_all_le hmem hall)

theorem deepBlueRule_active (npcLevel : Nat) (levels : List Nat) :
    (deepBlueRule npcLevel levels).active =
      deepBlueActiveOn npcLevel (highestAttackerLevel levels) := rfl

theorem deepBlueRule_levelGap (npcLevel : Nat) (levels : List Nat) :
    (deepBlueRule npcLevel levels).levelGap =
      deepBlueLevelGapOf npcLevel (highestAttackerLevel levels) := rfl

theorem deepBlueRule_penalty (npcLevel : Nat) (levels : List Nat) :
    (deepBlueRule npcLevel levels).penaltyPercent =
      deepBluePenaltyPercent npcLevel (highestAttackerLevel levels) := rfl

theorem deepBlueRule_chanceMultiplier (npcLevel : Nat) (levels : List Nat) :
    (deepBlueRule npcLevel levels).chanceMultiplier =
      deepBlueChanceMultiplier npcLevel (highestAttackerLevel levels) := rfl

theorem deepBlueRule_minimumChance (npcLevel : Nat) (levels : List Nat) :
    (deepBlueRule npcLevel levels).minimumChance =
      deepBlueMinimumChanceOn npcLevel (highestAttackerLevel levels) := rfl

theorem deepBlueLevelGapOf_eq_sub {npcLevel highestLevel : Nat} (h : npcLevel ≠ 0) :
    deepBlueLevelGapOf npcLevel highestLevel = highestLevel - npcLevel := by
  simp [deepBlueLevelGapOf, h]

theorem deepBlueLevelGapOf_mono {npcLevel h₁ h₂ : Nat} (h : h₁ ≤ h₂) :
    deepBlueLevelGapOf npcLevel h₁ ≤ deepBlueLevelGapOf npcLevel h₂ := by
  unfold deepBlueLevelGapOf
  by_cases h0 : npcLevel = 0
  · simp [h0]
  · simp only [h0, ↓reduceIte]
    omega

theorem deepBlueActiveOn_iff (npcLevel highestLevel : Nat) :
    deepBlueActiveOn npcLevel highestLevel = true ↔
      deepBlueLevelGap ≤ deepBlueLevelGapOf npcLevel highestLevel := by
  unfold deepBlueActiveOn
  exact decide_eq_true_iff

theorem deepBlueActiveOn_eq_false_iff (npcLevel highestLevel : Nat) :
    deepBlueActiveOn npcLevel highestLevel = false ↔
      deepBlueLevelGapOf npcLevel highestLevel < deepBlueLevelGap := by
  unfold deepBlueActiveOn
  rw [decide_eq_false_iff_not]
  constructor <;> omega

theorem deepBluePenaltyPercent_eq_of_active {npcLevel highestLevel : Nat}
    (h : deepBlueActiveOn npcLevel highestLevel = true) :
    deepBluePenaltyPercent npcLevel highestLevel =
      (deepBlueLevelGapOf npcLevel highestLevel - (deepBlueLevelGap - 1)) *
        deepBluePenaltyPerLevel := by
  unfold deepBluePenaltyPercent
  rw [h]
  simp

theorem deepBluePenaltyPercent_eq_zero_of_inactive {npcLevel highestLevel : Nat}
    (h : deepBlueActiveOn npcLevel highestLevel = false) :
    deepBluePenaltyPercent npcLevel highestLevel = 0 := by
  unfold deepBluePenaltyPercent
  rw [h]
  simp

theorem deepBluePenaltyPercent_mono {npcLevel h₁ h₂ : Nat} (h : h₁ ≤ h₂) :
    deepBluePenaltyPercent npcLevel h₁ ≤ deepBluePenaltyPercent npcLevel h₂ := by
  cases a1 : deepBlueActiveOn npcLevel h₁
  · rw [deepBluePenaltyPercent_eq_zero_of_inactive a1]
    exact Nat.zero_le _
  · have g1 := (deepBlueActiveOn_iff _ _).mp a1
    have g2 : deepBlueLevelGap ≤ deepBlueLevelGapOf npcLevel h₂ :=
      Nat.le_trans g1 (deepBlueLevelGapOf_mono h)
    have a2 : deepBlueActiveOn npcLevel h₂ = true :=
      (deepBlueActiveOn_iff _ _).mpr g2
    rw [deepBluePenaltyPercent_eq_of_active a1, deepBluePenaltyPercent_eq_of_active a2]
    have hgap := deepBlueLevelGapOf_mono (npcLevel := npcLevel) h
    rw [deepBlueLevelGap_eq, deepBluePenaltyPerLevel_eq]
    exact Nat.mul_le_mul_right 9 (Nat.sub_le_sub_right hgap 8)

theorem deepBlueChanceMultiplier_eq_of_active {npcLevel highestLevel : Nat}
    (h : deepBlueActiveOn npcLevel highestLevel = true) :
    deepBlueChanceMultiplier npcLevel highestLevel =
      (((100 - deepBluePenaltyPercent npcLevel highestLevel : Nat) : Rat) / 300) := by
  unfold deepBlueChanceMultiplier
  rw [h]
  simp

theorem deepBlueChanceMultiplier_eq_one_of_inactive {npcLevel highestLevel : Nat}
    (h : deepBlueActiveOn npcLevel highestLevel = false) :
    deepBlueChanceMultiplier npcLevel highestLevel = 1 := by
  unfold deepBlueChanceMultiplier
  rw [h]
  simp

theorem deepBlueChanceMultiplier_nonneg (npcLevel highestLevel : Nat) :
    0 ≤ deepBlueChanceMultiplier npcLevel highestLevel := by
  cases ha : deepBlueActiveOn npcLevel highestLevel
  · rw [deepBlueChanceMultiplier_eq_one_of_inactive ha]
    grind
  · rw [deepBlueChanceMultiplier_eq_of_active ha]
    have hcast : (0 : Rat) ≤
        ((100 - deepBluePenaltyPercent npcLevel highestLevel : Nat) : Rat) :=
      Rat.natCast_nonneg
    grind

theorem deepBlueChanceMultiplier_le_one_third {npcLevel highestLevel : Nat}
    (h : deepBlueActiveOn npcLevel highestLevel = true) :
    deepBlueChanceMultiplier npcLevel highestLevel ≤ 1 / 3 := by
  unfold deepBlueChanceMultiplier
  rw [h]
  simp only [↓reduceIte]
  have hle : ((100 - deepBluePenaltyPercent npcLevel highestLevel : Nat) : Rat) ≤ 100 :=
    Rat.natCast_le_natCast.mpr (Nat.sub_le 100 _)
  grind

theorem deepBlueChanceMultiplier_le_one (npcLevel highestLevel : Nat) :
    deepBlueChanceMultiplier npcLevel highestLevel ≤ 1 := by
  cases ha : deepBlueActiveOn npcLevel highestLevel
  · rw [deepBlueChanceMultiplier_eq_one_of_inactive ha]
    grind
  · rw [deepBlueChanceMultiplier_eq_of_active ha]
    have hle : ((100 - deepBluePenaltyPercent npcLevel highestLevel : Nat) : Rat) ≤ 100 :=
      Rat.natCast_le_natCast.mpr (Nat.sub_le 100 _)
    grind

theorem deepBlueChanceMultiplier_antitone {npcLevel h₁ h₂ : Nat} (h : h₁ ≤ h₂) :
    deepBlueChanceMultiplier npcLevel h₂ ≤ deepBlueChanceMultiplier npcLevel h₁ := by
  cases a1 : deepBlueActiveOn npcLevel h₁
  · rw [deepBlueChanceMultiplier_eq_one_of_inactive a1]
    exact deepBlueChanceMultiplier_le_one npcLevel h₂
  · have g1 := (deepBlueActiveOn_iff _ _).mp a1
    have g2 : deepBlueLevelGap ≤ deepBlueLevelGapOf npcLevel h₂ :=
      Nat.le_trans g1 (deepBlueLevelGapOf_mono h)
    have a2 : deepBlueActiveOn npcLevel h₂ = true :=
      (deepBlueActiveOn_iff _ _).mpr g2
    rw [deepBlueChanceMultiplier_eq_of_active a1, deepBlueChanceMultiplier_eq_of_active a2]
    have hp := deepBluePenaltyPercent_mono (npcLevel := npcLevel) h
    have hsub : 100 - deepBluePenaltyPercent npcLevel h₂ ≤
        100 - deepBluePenaltyPercent npcLevel h₁ :=
      Nat.sub_le_sub_left hp 100
    have hcast := Rat.natCast_le_natCast.mpr hsub
    grind

theorem deepBlueRule_inactive_of_gap_lt {npcLevel highestLevel : Nat}
    (h : deepBlueLevelGapOf npcLevel highestLevel < deepBlueLevelGap) :
    (deepBlueRule npcLevel [highestLevel]).active = false ∧
      (deepBlueRule npcLevel [highestLevel]).penaltyPercent = 0 ∧
      (deepBlueRule npcLevel [highestLevel]).chanceMultiplier = 1 ∧
      (deepBlueRule npcLevel [highestLevel]).minimumChance = 0 := by
  have hi : deepBlueActiveOn npcLevel highestLevel = false :=
    (deepBlueActiveOn_eq_false_iff _ _).mpr h
  rw [deepBlueRule_active, deepBlueRule_penalty, deepBlueRule_chanceMultiplier,
    deepBlueRule_minimumChance, highestAttackerLevel_singleton]
  simp [hi, deepBluePenaltyPercent, deepBlueChanceMultiplier,
    deepBlueMinimumChanceOn]

theorem deepBlueRule_active_of_gap_ge {npcLevel highestLevel : Nat}
    (h : deepBlueLevelGap ≤ deepBlueLevelGapOf npcLevel highestLevel) :
    (deepBlueRule npcLevel [highestLevel]).active = true ∧
      (deepBlueRule npcLevel [highestLevel]).minimumChance = minDeepBlueChance ∧
      (deepBlueRule npcLevel [highestLevel]).penaltyPercent =
        (deepBlueLevelGapOf npcLevel highestLevel - (deepBlueLevelGap - 1)) *
          deepBluePenaltyPerLevel := by
  have ha : deepBlueActiveOn npcLevel highestLevel = true :=
    (deepBlueActiveOn_iff _ _).mpr h
  rw [deepBlueRule_active, deepBlueRule_penalty, deepBlueRule_minimumChance,
    highestAttackerLevel_singleton]
  simp [ha, deepBluePenaltyPercent, deepBlueMinimumChanceOn]

theorem deepBlueRule_gap8_inactive :
    (deepBlueRule 10 [18]).active = false ∧
      (deepBlueRule 10 [18]).penaltyPercent = 0 ∧
      (deepBlueRule 10 [18]).chanceMultiplier = 1 ∧
      (deepBlueRule 10 [18]).minimumChance = 0 := by
  apply deepBlueRule_inactive_of_gap_lt
  decide

theorem deepBlueRule_gap9 :
    (deepBlueRule 10 [19]).active = true ∧
      (deepBlueRule 10 [19]).levelGap = 9 ∧
      (deepBlueRule 10 [19]).penaltyPercent = 9 ∧
      (deepBlueRule 10 [19]).chanceMultiplier = 91 / 300 ∧
      (deepBlueRule 10 [19]).minimumChance = 1 / 10000 := by
  have ha : deepBlueActiveOn 10 19 = true := by decide
  have hp : deepBluePenaltyPercent 10 19 = 9 := by decide
  refine ⟨?_, ?_, ?_, ?_, ?_⟩
  · rw [deepBlueRule_active, highestAttackerLevel_singleton]; exact ha
  · rw [deepBlueRule_levelGap, highestAttackerLevel_singleton]; decide
  · rw [deepBlueRule_penalty, highestAttackerLevel_singleton, hp]
  · rw [deepBlueRule_chanceMultiplier, highestAttackerLevel_singleton,
      deepBlueChanceMultiplier_eq_of_active ha, hp]
    rfl
  · rw [deepBlueRule_minimumChance, highestAttackerLevel_singleton,
      deepBlueMinimumChanceOn]
    simp [ha, minDeepBlueChance_eq]

theorem deepBlueRule_gap10 :
    (deepBlueRule 10 [20]).active = true ∧
      (deepBlueRule 10 [20]).levelGap = 10 ∧
      (deepBlueRule 10 [20]).penaltyPercent = 18 ∧
      (deepBlueRule 10 [20]).chanceMultiplier = 82 / 300 ∧
      (deepBlueRule 10 [20]).minimumChance = 1 / 10000 := by
  have ha : deepBlueActiveOn 10 20 = true := by decide
  have hp : deepBluePenaltyPercent 10 20 = 18 := by decide
  refine ⟨?_, ?_, ?_, ?_, ?_⟩
  · rw [deepBlueRule_active, highestAttackerLevel_singleton]; exact ha
  · rw [deepBlueRule_levelGap, highestAttackerLevel_singleton]; decide
  · rw [deepBlueRule_penalty, highestAttackerLevel_singleton, hp]
  · rw [deepBlueRule_chanceMultiplier, highestAttackerLevel_singleton,
      deepBlueChanceMultiplier_eq_of_active ha, hp]
    rfl
  · rw [deepBlueRule_minimumChance, highestAttackerLevel_singleton,
      deepBlueMinimumChanceOn]
    simp [ha, minDeepBlueChance_eq]

theorem deepBlueRule_gap20_zero_multiplier :
    (deepBlueRule 10 [30]).active = true ∧
      (deepBlueRule 10 [30]).penaltyPercent = 108 ∧
      (deepBlueRule 10 [30]).chanceMultiplier = 0 ∧
      (deepBlueRule 10 [30]).minimumChance = 1 / 10000 := by
  have ha : deepBlueActiveOn 10 30 = true := by decide
  have hp : deepBluePenaltyPercent 10 30 = 108 := by decide
  refine ⟨?_, ?_, ?_, ?_⟩
  · rw [deepBlueRule_active, highestAttackerLevel_singleton]; exact ha
  · rw [deepBlueRule_penalty, highestAttackerLevel_singleton, hp]
  · rw [deepBlueRule_chanceMultiplier, highestAttackerLevel_singleton,
      deepBlueChanceMultiplier_eq_of_active ha, hp]
    have hsub : (100 - 108 : Nat) = 0 := by omega
    rw [hsub]
    grind
  · rw [deepBlueRule_minimumChance, highestAttackerLevel_singleton,
      deepBlueMinimumChanceOn]
    simp [ha, minDeepBlueChance_eq]

theorem deepBlueMinimumChanceOn_active {npcLevel highestLevel : Nat}
    (h : deepBlueActiveOn npcLevel highestLevel = true) :
    deepBlueMinimumChanceOn npcLevel highestLevel = minDeepBlueChance := by
  unfold deepBlueMinimumChanceOn
  rw [h]
  simp

theorem deepBlueMinimumChanceOn_inactive {npcLevel highestLevel : Nat}
    (h : deepBlueActiveOn npcLevel highestLevel = false) :
    deepBlueMinimumChanceOn npcLevel highestLevel = 0 := by
  unfold deepBlueMinimumChanceOn
  rw [h]
  simp

theorem deepBlueRate_inactive (baseRate dropRate : Rat) (hasAdena : Bool)
    (rule : DeepBlueRule) (h : rule.active = false) :
    deepBlueRate baseRate dropRate hasAdena rule = baseRate := by
  unfold deepBlueRate
  rw [h]
  simp

theorem deepBlueRate_adena_x1 (rule : DeepBlueRule) (h : rule.active = true) :
    deepBlueRate 1 1 true rule = rule.chanceMultiplier := by
  unfold deepBlueRate
  rw [h]
  simp
  grind

theorem deepBlueRate_adena_preset_cancels (rule : DeepBlueRule) (h : rule.active = true)
    {r : Rat} (hr : 0 < r) :
    deepBlueRate r r true rule = rule.chanceMultiplier := by
  unfold deepBlueRate
  rw [h]
  simp only [↓reduceIte, hr]
  grind

theorem deepBlueRate_adena_zero_drop_rate (rule : DeepBlueRule)
    (h : rule.active = true) (baseRate : Rat) (hdrop : ¬ 0 < (0 : Rat)) :
    deepBlueRate baseRate 0 true rule = 0 := by
  unfold deepBlueRate
  rw [h]
  simp [hdrop]

theorem groupChance_le_100 (overall rate minimumChance : Rat) :
    groupChance overall rate minimumChance ≤ 100 := by
  unfold groupChance
  grind

theorem groupChance_ge_minimum (overall rate minimumChance : Rat)
    (h : minimumChance ≤ 100) :
    minimumChance ≤ groupChance overall rate minimumChance := by
  unfold groupChance
  grind

theorem groupChance_mono_rate {overall r₁ r₂ minimumChance : Rat}
    (ho : 0 ≤ overall) (h : r₁ ≤ r₂) :
    groupChance overall r₁ minimumChance ≤ groupChance overall r₂ minimumChance := by
  unfold groupChance
  have hmul : overall * r₁ ≤ overall * r₂ := by
    have := Rat.mul_le_mul_of_nonneg_left h ho
    grind
  grind

theorem spoilGuaranteed_add_remainder (u : Nat) :
    spoilGuaranteed u * 1_000_000 + spoilRemainderUnits u = u := by
  unfold spoilGuaranteed spoilRemainderUnits
  have h := Nat.div_add_mod u 1_000_000
  omega

theorem spoilRemainderUnits_lt (u : Nat) : spoilRemainderUnits u < 1_000_000 := by
  unfold spoilRemainderUnits
  exact Nat.mod_lt u (by decide)

theorem spoilGuaranteed_eq_zero_iff (u : Nat) :
    spoilGuaranteed u = 0 ↔ u < 1_000_000 := by
  unfold spoilGuaranteed
  have h := Nat.div_eq_zero_iff (a := u) (b := 1_000_000)
  constructor
  · intro hz
    rcases h.mp hz with h0 | hlt
    · exact absurd h0 (by decide)
    · exact hlt
  · intro hlt
    exact h.mpr (Or.inr hlt)

theorem spoilGuaranteed_pos_iff (u : Nat) :
    0 < spoilGuaranteed u ↔ 1_000_000 ≤ u := by
  unfold spoilGuaranteed
  constructor
  · intro h; omega
  · intro h; exact Nat.div_pos h (by decide)

theorem spoilRemainderPercent_nonneg (u : Nat) :
    0 ≤ spoilRemainderPercent u := by
  unfold spoilRemainderPercent
  have h : (0 : Rat) ≤ ((spoilRemainderUnits u : Nat) : Rat) := Rat.natCast_nonneg
  grind

theorem spoilRemainderPercent_lt_100 (u : Nat) :
    spoilRemainderPercent u < 100 := by
  unfold spoilRemainderPercent
  have hlt := spoilRemainderUnits_lt u
  have hr : ((spoilRemainderUnits u : Nat) : Rat) < (1_000_000 : Rat) :=
    Rat.natCast_lt_natCast.mpr hlt
  grind

theorem spoilScaledChance_lt_100_iff (u : Nat) :
    ((u : Rat) / 10000) < 100 ↔ u < 1_000_000 := by
  rw [Rat.div_lt_iff (by grind : (0 : Rat) < 10000)]
  have h : (100 : Rat) * 10000 = (1_000_000 : Rat) := by grind
  rw [h]
  exact Rat.natCast_lt_natCast

theorem spoilChanceUnits_ge_one_of_positive {baseRate baseChance rate : Rat}
    (hR : 0 < baseRate) (hB : 0 < baseChance) :
    1 ≤ spoilChanceUnits baseRate baseChance rate := by
  unfold spoilChanceUnits
  have hpos : 0 < baseRate ∧ 0 < baseChance := ⟨hR, hB⟩
  simp only [hpos, ↓reduceIte]
  exact Nat.le_max_left _ _

theorem spoilChanceUnits_eq_zero_of_nonpositive {baseRate baseChance rate : Rat}
    (h : ¬ (0 < baseRate ∧ 0 < baseChance)) :
    spoilChanceUnits baseRate baseChance rate = 0 := by
  unfold spoilChanceUnits
  simp [h]

theorem spoilScaledChance_nonneg (baseRate baseChance rate : Rat) :
    0 ≤ spoilScaledChance baseRate baseChance rate := by
  unfold spoilScaledChance
  have hc : (0 : Rat) ≤ ((spoilChanceUnits baseRate baseChance rate : Nat) : Rat) :=
    Rat.natCast_nonneg
  grind

theorem spoilScaledChance_pos_of_positive {baseRate baseChance rate : Rat}
    (hR : 0 < baseRate) (hB : 0 < baseChance) :
    0 < spoilScaledChance baseRate baseChance rate := by
  unfold spoilScaledChance
  have h1 := spoilChanceUnits_ge_one_of_positive (rate := rate) hR hB
  have hc : (0 : Rat) < ((spoilChanceUnits baseRate baseChance rate : Nat) : Rat) :=
    Rat.natCast_pos.mpr (by omega)
  grind

theorem spoilChanceUnits_floor_below_001 :
    spoilChanceUnits 1 (1 / 100) (1 / 1000) = 1 := by
  unfold spoilChanceUnits
  have h1 : (0 : Rat) < 1 := by grind
  have h2 : (0 : Rat) < 1 / 100 := by grind
  simp [h1, h2]
  have ht : roundHalfUp ((1 / 100 : Rat) * (1 / 1000) * 10000) = 0 := by
    apply roundHalfUp_eq_of_bounds (n := 0) <;> grind
  unfold roundHalfUpClamped
  rw [ht]
  decide

theorem spoilChanceUnits_tie_rounds_up :
    spoilChanceUnits 1 (1 / 4) (1 / 8) = 313 := by
  unfold spoilChanceUnits
  have h1 : (0 : Rat) < 1 := by grind
  have h2 : (0 : Rat) < 1 / 4 := by grind
  simp [h1, h2]
  have ht : roundHalfUp ((1 / 4 : Rat) * (1 / 8) * 10000) = 313 := by
    apply roundHalfUp_eq_of_bounds (n := 313) <;> grind
  unfold roundHalfUpClamped
  rw [ht]
  decide

theorem spoilChanceUnits_second_tie_rounds_up :
    spoilChanceUnits 1 (1 / 4) (3 / 8) = 938 := by
  unfold spoilChanceUnits
  have h1 : (0 : Rat) < 1 := by grind
  have h2 : (0 : Rat) < 1 / 4 := by grind
  simp [h1, h2]
  have ht : roundHalfUp ((1 / 4 : Rat) * (3 / 8) * 10000) = 938 := by
    apply roundHalfUp_eq_of_bounds (n := 938) <;> grind
  unfold roundHalfUpClamped
  rw [ht]
  decide

theorem spoilChanceUnits_below_tie_rounds_down :
    spoilChanceUnits 1 (1 / 4) (1 / 16) = 156 := by
  unfold spoilChanceUnits
  have h1 : (0 : Rat) < 1 := by grind
  have h2 : (0 : Rat) < 1 / 4 := by grind
  simp [h1, h2]
  have ht : roundHalfUp ((1 / 4 : Rat) * (1 / 16) * 10000) = 156 := by
    apply roundHalfUp_eq_of_bounds (n := 156) <;> grind
  unfold roundHalfUpClamped
  rw [ht]
  decide

theorem spoilGuaranteed_known_values :
    spoilGuaranteed 0 = 0 ∧ spoilGuaranteed 999_999 = 0 ∧
      spoilGuaranteed 1_000_000 = 1 ∧ spoilGuaranteed 1_500_000 = 1 ∧
      spoilGuaranteed 200_000_000 = 200 := by
  decide

theorem spoilRemainderUnits_known_values :
    spoilRemainderUnits 0 = 0 ∧ spoilRemainderUnits 999_999 = 999_999 ∧
      spoilRemainderUnits 1_000_000 = 0 ∧ spoilRemainderUnits 1_500_000 = 500_000 := by
  decide

theorem spoilGuaranteed_zero_iff_scaled_lt_100 (baseRate baseChance rate : Rat) :
    spoilGuaranteed (spoilChanceUnits baseRate baseChance rate) = 0 ↔
      spoilScaledChance baseRate baseChance rate < 100 := by
  unfold spoilScaledChance
  rw [spoilGuaranteed_eq_zero_iff]
  exact (spoilScaledChance_lt_100_iff (spoilChanceUnits baseRate baseChance rate)).symm

theorem spoilMinAmount_pos (itemMin : Nat) : 1 ≤ spoilMinAmount itemMin := by
  unfold spoilMinAmount
  exact Nat.le_max_left 1 itemMin

theorem spoilMaxAmount_ge_min (itemMin itemMax : Nat) :
    spoilMinAmount itemMin ≤ spoilMaxAmount itemMin itemMax := by
  unfold spoilMaxAmount
  exact Nat.le_max_left _ _

theorem spoilYieldMin_eq_zero_of_no_guarantee {itemMin scaledUnits : Nat}
    (h : spoilGuaranteed scaledUnits = 0) :
    spoilYieldMin itemMin scaledUnits = 0 := by
  unfold spoilYieldMin
  rw [h]
  simp

theorem spoilYieldMax_eq_zero_of_zero_units {itemMin itemMax : Nat} :
    spoilYieldMax itemMin itemMax 0 = 0 := by
  unfold spoilYieldMax
  have hg : spoilGuaranteed 0 = 0 := by decide
  have hr : spoilRemainderUnits 0 = 0 := by decide
  simp [hg, hr]

theorem spoilYieldMin_le_max (itemMin itemMax scaledUnits : Nat)
    (hminmax : itemMin ≤ itemMax) :
    spoilYieldMin itemMin scaledUnits ≤ spoilYieldMax itemMin itemMax scaledUnits := by
  unfold spoilYieldMin spoilYieldMax
  by_cases hg : 0 < spoilGuaranteed scaledUnits
  · rw [if_pos hg]
    have h1 : spoilMinAmount itemMin ≤ spoilMaxAmount itemMin itemMax :=
      spoilMaxAmount_ge_min itemMin itemMax
    have hmul1 : spoilMinAmount itemMin * spoilGuaranteed scaledUnits ≤
        spoilMaxAmount itemMin itemMax * spoilGuaranteed scaledUnits :=
      Nat.mul_le_mul_right (spoilGuaranteed scaledUnits) h1
    have hgk : spoilGuaranteed scaledUnits ≤
        spoilGuaranteed scaledUnits +
          (if 0 < spoilRemainderUnits scaledUnits then 1 else 0) :=
      Nat.le_add_right _ _
    have hmul2 : spoilMaxAmount itemMin itemMax * spoilGuaranteed scaledUnits ≤
        (spoilGuaranteed scaledUnits +
            (if 0 < spoilRemainderUnits scaledUnits then 1 else 0)) *
          spoilMaxAmount itemMin itemMax := by
      calc spoilMaxAmount itemMin itemMax * spoilGuaranteed scaledUnits
          = spoilGuaranteed scaledUnits * spoilMaxAmount itemMin itemMax := Nat.mul_comm _ _
        _ ≤ (spoilGuaranteed scaledUnits +
              (if 0 < spoilRemainderUnits scaledUnits then 1 else 0)) *
            spoilMaxAmount itemMin itemMax :=
          Nat.mul_le_mul_right (spoilMaxAmount itemMin itemMax) hgk
    exact Nat.le_trans hmul1 hmul2
  · rw [if_neg hg]
    exact Nat.zero_le _

end C4Spec.Proofs.Drops
