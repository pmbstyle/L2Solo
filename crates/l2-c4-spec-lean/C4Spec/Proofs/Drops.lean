import C4Spec.Drops
import C4Spec.Proofs.Rewards
import C4Spec.Proofs.Rounding

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Drops

open C4Spec.Drops C4Spec.Rates C4Spec.Rounding C4Spec.Rng C4Spec.Items
open C4Spec.Rewards C4Spec.Proofs.Rewards C4Spec.Proofs.Rounding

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

-- ## Drop group classification, roll, selection, amount, scatter, PK/NPC drops

/-- C4 default profile (all rates 1, preset x1). -/
def profileX1 : RateProfile := RateProfile.c4Default

/-- Profile for preset x10 with default per-path rates. -/
def profileX10 : RateProfile :=
  { preset := "x10", multiplier := 10, exp := 10, sp := 10, adena := 10, drop := 10,
    epicDrop := 1, spoil := 10, questDrop := 1, questReward := 10, questAdena := 10,
    questExp := 10, questSp := 10 }

def profileSpoil7 : RateProfile :=
  { profileX10 with drop := 50, spoil := 70 }

def profileDrop5 : RateProfile :=
  { profileX10 with drop := 50, spoil := 50 }

def profileEpic25 : RateProfile := { profileX10 with epicDrop := 5 / 2 }

def profileZero : RateProfile :=
  { RateProfile.c4Default with adena := 0, drop := 0, epicDrop := 0, spoil := 0 }

def profileCustom : RateProfile :=
  { RateProfile.c4Default with adena := 4, drop := 5, epicDrop := 5 / 2, spoil := 7 }

def mkItem (selfId : Nat) (chance : Option Rat := some 100) : DropItem :=
  { selfId := selfId, chance := chance }

def mkGroup (overall : Rat) (epic : Bool) (items : List DropItem := []) : DropGroup :=
  { overall := overall, epic := epic, items := items }

theorem groupRate_known_values :
    groupRateOf .drop (mkGroup 100 false [mkItem 1060]) profileX1 = 1 ∧
    groupRateOf .drop (mkGroup 100 false [mkItem 57]) profileX1 = 1 ∧
    groupRateOf .spoil (mkGroup 100 false [mkItem 57]) profileX1 = 1 ∧
    groupRateOf .drop (mkGroup 100 false [mkItem 1060]) profileX10 = 10 ∧
    groupRateOf .spoil (mkGroup 100 false [mkItem 1060]) profileX10 = 10 ∧
    groupRateOf .spoil (mkGroup 100 false [mkItem 1060]) profileSpoil7 = 70 ∧
    groupRateOf .spoil (mkGroup 100 false [mkItem 1060]) profileDrop5 = 50 ∧
    groupRateOf .drop (mkGroup 100 true [mkItem 6660]) profileX10 = 1 ∧
    groupRateOf .drop (mkGroup 100 true [mkItem 6660]) profileEpic25 = 5 / 2 ∧
    groupRateOf .spoil (mkGroup 100 true [mkItem 6660]) profileX10 = 10 ∧
    groupRateOf .drop (mkGroup 100 true [mkItem 57]) profileEpic25 = 5 / 2 ∧
    groupRateOf .spoil (mkGroup 100 true [mkItem 57]) profileX10 = 10 ∧
    groupRateOf .drop (mkGroup 100 false [mkItem 1060]) profileZero = 0 ∧
    groupRateOf .drop (mkGroup 100 false [mkItem 57]) profileZero = 0 ∧
    groupRateOf .spoil (mkGroup 100 false [mkItem 1060]) profileCustom = 7 ∧
    groupRateOf .spoil (mkGroup 100 false [mkItem 57]) profileCustom = 4 ∧
    groupRateOf .drop (mkGroup 100 false [mkItem 1060, mkItem 57]) profileCustom = 4 := by
  simp +decide [groupRateOf, groupRate, DropGroup.shape, hasAdenaId, mkItem, mkGroup, profileX1,
    profileX10, profileSpoil7, profileDrop5, profileEpic25, profileZero, profileCustom]

/-- `hasAdenaId` detects item 57 anywhere in the group row list. -/
theorem hasAdenaId_iff (ids : List Nat) :
    hasAdenaId ids = true ↔ 57 ∈ ids := by
  unfold hasAdenaId
  simp [List.any_eq_true]

theorem groupRate_selector (kind : DropKind) (group : DropGroupShape) (profile : RateProfile) :
    groupRate kind group profile = profile.epicDrop ∨
    groupRate kind group profile = profile.adena ∨
    groupRate kind group profile = profile.spoil ∨
    groupRate kind group profile = profile.drop := by
  by_cases h1 : kind = .drop ∧ group.epic = true
  · left; simp [groupRate, h1]
  · by_cases h2 : group.hasAdena = true
    · right; left; simp [groupRate, h1, h2]
    · by_cases h3 : kind = .spoil
      · right; right; left; simp [groupRate, h1, h2, h3]
      · right; right; right; simp [groupRate, h1, h2, h3]

/-- Epic rate takes precedence over Adena for drop groups and is ignored for
spoil groups (even when Adena is present). -/
theorem groupRate_epic_precedence (profile : RateProfile) :
    groupRate .drop { epic := true, hasAdena := true } profile = profile.epicDrop ∧
    groupRate .spoil { epic := true, hasAdena := true } profile = profile.adena ∧
    groupRate .spoil { epic := true, hasAdena := false } profile = profile.spoil := by
  simp [groupRate]

-- Drop chance roll.

theorem rewardGroupRoll_hit_iff (kind : DropKind) (group : DropGroup)
    (profile : RateProfile) (npcLevel killerLevel : Nat)
    (attackerLevels : List Nat) (u : Rat) :
    (rewardGroupRoll kind group profile npcLevel killerLevel attackerLevels u).hit = true ↔
      0 < (rewardGroupRoll kind group profile npcLevel killerLevel attackerLevels u).chance ∧
      u * 100 ≤ (rewardGroupRoll kind group profile npcLevel killerLevel attackerLevels u).chance := by
  simp [rewardGroupRoll, Bool.and_eq_true, decide_eq_true_eq]

theorem rewardGroupRoll_chance_le_100 (kind : DropKind) (group : DropGroup)
    (profile : RateProfile) (npcLevel killerLevel : Nat)
    (attackerLevels : List Nat) (u : Rat) :
    (rewardGroupRoll kind group profile npcLevel killerLevel attackerLevels u).chance ≤ 100 :=
  groupChance_le_100 _ _ _

theorem rewardGroupRoll_chance_ge_minimum (kind : DropKind) (group : DropGroup)
    (profile : RateProfile) (npcLevel killerLevel : Nat)
    (attackerLevels : List Nat) (u : Rat) :
    (rewardGroupRoll kind group profile npcLevel killerLevel attackerLevels u).rule.minimumChance ≤
      (rewardGroupRoll kind group profile npcLevel killerLevel attackerLevels u).chance := by
  apply groupChance_ge_minimum
  change deepBlueMinimumChanceOn _ _ ≤ 100
  unfold deepBlueMinimumChanceOn
  split
  · unfold minDeepBlueChance; grind
  · grind

theorem rewardGroupRoll_tie_hit (kind : DropKind) (group : DropGroup)
    (profile : RateProfile) (npcLevel killerLevel : Nat)
    (attackerLevels : List Nat) (u : Rat)
    (hpos : 0 < (rewardGroupRoll kind group profile npcLevel killerLevel attackerLevels u).chance)
    (htie : u * 100 =
      (rewardGroupRoll kind group profile npcLevel killerLevel attackerLevels u).chance) :
    (rewardGroupRoll kind group profile npcLevel killerLevel attackerLevels u).hit = true := by
  rw [rewardGroupRoll_hit_iff]
  have hle : u * 100 ≤
      (rewardGroupRoll kind group profile npcLevel killerLevel attackerLevels u).chance := by
    grind
  exact ⟨hpos, hle⟩

theorem rewardGroupRoll_miss_above (kind : DropKind) (group : DropGroup)
    (profile : RateProfile) (npcLevel killerLevel : Nat)
    (attackerLevels : List Nat) (u : Rat)
    (habove : (rewardGroupRoll kind group profile npcLevel killerLevel attackerLevels u).chance <
      u * 100) :
    (rewardGroupRoll kind group profile npcLevel killerLevel attackerLevels u).hit = false := by
  by_cases h : (rewardGroupRoll kind group profile npcLevel killerLevel attackerLevels u).hit = true
  · rw [rewardGroupRoll_hit_iff] at h
    have hfalse : False := by grind
    exact hfalse.elim
  · cases hb : (rewardGroupRoll kind group profile npcLevel killerLevel attackerLevels u).hit <;> simp_all

/-- Inactive rules leave the chance unpenalized: overall 0 misses with chance 0. -/
theorem chance_overall0_inactive_miss :
    (rewardGroupRoll .drop (mkGroup 0 false [mkItem 1060]) profileX1 10 10 [] 0).chance = 0 ∧
    (rewardGroupRoll .drop (mkGroup 0 false [mkItem 1060]) profileX1 10 10 [] 0).hit = false ∧
    (rewardGroupRoll .drop (mkGroup 0 false [mkItem 1060]) profileX1 10 10 [] 0).amountMultiplier = 1 ∧
    (rewardGroupRoll .drop (mkGroup 0 false [mkItem 1060]) profileX1 10 10 [] 0).itemRate = 1 := by
  simp +decide [rewardGroupRoll, adjustedGroupRate, groupRate, DropGroup.shape, hasAdenaId,
    deepBlueRule, highestAttackerLevel, deepBlueActiveOn, deepBlueLevelGapOf, deepBlueLevelGap,
    deepBluePenaltyPercent, deepBluePenaltyPerLevel, deepBlueChanceMultiplier,
    deepBlueChanceDivisor, deepBlueMinimumChanceOn, minDeepBlueChance, groupChance,
    amountMultiplier, Rat.max_def, Rat.min_def, mkGroup, mkItem, profileX1, profileX10,
    RateProfile.c4Default]
  try grind

/-- While Deep Blue is active the `0.0001%` minimum chance lets an overall-0
group land on a zero roll (npc 10, killer 20: gap 10, penalty 18%, multiplier 82/300). -/
theorem chance_deep_blue_min_chance_hit :
    (rewardGroupRoll .drop (mkGroup 0 false [mkItem 1060]) profileX1 10 20 [] 0).chance = 1 / 10000 ∧
    (rewardGroupRoll .drop (mkGroup 0 false [mkItem 1060]) profileX1 10 20 [] 0).hit = true ∧
    (rewardGroupRoll .drop (mkGroup 0 false [mkItem 1060]) profileX1 10 20 [] 0).rule.active = true ∧
    (rewardGroupRoll .drop (mkGroup 0 false [mkItem 1060]) profileX1 10 20 [] 0).rule.penaltyPercent = 18 ∧
    (rewardGroupRoll .drop (mkGroup 0 false [mkItem 1060]) profileX1 10 20 [] 0).rule.chanceMultiplier = 82 / 300 ∧
    (rewardGroupRoll .drop (mkGroup 0 false [mkItem 1060]) profileX1 10 20 [] 0).amountMultiplier = 1 ∧
    (rewardGroupRoll .drop (mkGroup 0 false [mkItem 1060]) profileX1 10 20 [] 0).itemRate = 1 := by
  simp +decide [rewardGroupRoll, adjustedGroupRate, groupRate, DropGroup.shape, hasAdenaId,
    deepBlueRule, highestAttackerLevel, deepBlueActiveOn, deepBlueLevelGapOf, deepBlueLevelGap,
    deepBluePenaltyPercent, deepBluePenaltyPerLevel, deepBlueChanceMultiplier,
    deepBlueChanceDivisor, deepBlueMinimumChanceOn, minDeepBlueChance, groupChance,
    amountMultiplier, Rat.max_def, Rat.min_def, mkGroup, mkItem, profileX1, profileX10,
    RateProfile.c4Default]
  try grind

theorem chance_overall1_tie_hit :
    (rewardGroupRoll .drop (mkGroup 1 false [mkItem 1060]) profileX1 10 10 [] (1 / 100)).hit = true ∧
    (rewardGroupRoll .drop (mkGroup 1 false [mkItem 1060]) profileX1 10 10 [] (1 / 100)).chance = 1 := by
  simp +decide [rewardGroupRoll, adjustedGroupRate, groupRate, DropGroup.shape, hasAdenaId,
    deepBlueRule, highestAttackerLevel, deepBlueActiveOn, deepBlueLevelGapOf, deepBlueLevelGap,
    deepBluePenaltyPercent, deepBluePenaltyPerLevel, deepBlueChanceMultiplier,
    deepBlueChanceDivisor, deepBlueMinimumChanceOn, minDeepBlueChance, groupChance,
    amountMultiplier, Rat.max_def, Rat.min_def, mkGroup, mkItem, profileX1, profileX10,
    RateProfile.c4Default]
  try grind

theorem chance_overall1_just_above_miss :
    (rewardGroupRoll .drop (mkGroup 1 false [mkItem 1060]) profileX1 10 10 [] (10001 / 1000000)).hit = false ∧
    (rewardGroupRoll .drop (mkGroup 1 false [mkItem 1060]) profileX1 10 10 [] (10001 / 1000000)).chance = 1 := by
  simp +decide [rewardGroupRoll, adjustedGroupRate, groupRate, DropGroup.shape, hasAdenaId,
    deepBlueRule, highestAttackerLevel, deepBlueActiveOn, deepBlueLevelGapOf, deepBlueLevelGap,
    deepBluePenaltyPercent, deepBluePenaltyPerLevel, deepBlueChanceMultiplier,
    deepBlueChanceDivisor, deepBlueMinimumChanceOn, minDeepBlueChance, groupChance,
    amountMultiplier, Rat.max_def, Rat.min_def, mkGroup, mkItem, profileX1, profileX10,
    RateProfile.c4Default]
  try grind

theorem chance_overall50_tie_and_miss :
    (rewardGroupRoll .drop (mkGroup 50 false [mkItem 1060]) profileX1 10 10 [] (1 / 2)).hit = true ∧
    (rewardGroupRoll .drop (mkGroup 50 false [mkItem 1060]) profileX1 10 10 [] (1 / 2)).chance = 50 ∧
    (rewardGroupRoll .drop (mkGroup 50 false [mkItem 1060]) profileX1 10 10 [] (500001 / 1000000)).hit = false := by
  simp +decide [rewardGroupRoll, adjustedGroupRate, groupRate, DropGroup.shape, hasAdenaId,
    deepBlueRule, highestAttackerLevel, deepBlueActiveOn, deepBlueLevelGapOf, deepBlueLevelGap,
    deepBluePenaltyPercent, deepBluePenaltyPerLevel, deepBlueChanceMultiplier,
    deepBlueChanceDivisor, deepBlueMinimumChanceOn, minDeepBlueChance, groupChance,
    amountMultiplier, Rat.max_def, Rat.min_def, mkGroup, mkItem, profileX1, profileX10,
    RateProfile.c4Default]
  try grind

theorem chance_overall100_max_roll_hit :
    (rewardGroupRoll .drop (mkGroup 100 false [mkItem 1060]) profileX1 10 10 [] (999999 / 1000000)).hit = true ∧
    (rewardGroupRoll .drop (mkGroup 100 false [mkItem 1060]) profileX1 10 10 [] (999999 / 1000000)).chance = 100 := by
  simp +decide [rewardGroupRoll, adjustedGroupRate, groupRate, DropGroup.shape, hasAdenaId,
    deepBlueRule, highestAttackerLevel, deepBlueActiveOn, deepBlueLevelGapOf, deepBlueLevelGap,
    deepBluePenaltyPercent, deepBluePenaltyPerLevel, deepBlueChanceMultiplier,
    deepBlueChanceDivisor, deepBlueMinimumChanceOn, minDeepBlueChance, groupChance,
    amountMultiplier, Rat.max_def, Rat.min_def, mkGroup, mkItem, profileX1, profileX10,
    RateProfile.c4Default]
  try grind

theorem chance_overall200_yield_chance100 :
    (rewardGroupRoll .drop (mkGroup 200 false [mkItem 1060]) profileX1 10 10 [] (999 / 1000)).chance = 100 ∧
    (rewardGroupRoll .drop (mkGroup 200 false [mkItem 1060]) profileX1 10 10 [] (999 / 1000)).hit = true ∧
    (rewardGroupRoll .drop (mkGroup 200 false [mkItem 1060]) profileX1 10 10 [] (999 / 1000)).amountMultiplier = 2 ∧
    (rewardGroupRoll .drop (mkGroup 200 false [mkItem 1060]) profileX1 10 10 [] (999 / 1000)).itemRate = 1 := by
  simp +decide [rewardGroupRoll, adjustedGroupRate, groupRate, DropGroup.shape, hasAdenaId,
    deepBlueRule, highestAttackerLevel, deepBlueActiveOn, deepBlueLevelGapOf, deepBlueLevelGap,
    deepBluePenaltyPercent, deepBluePenaltyPerLevel, deepBlueChanceMultiplier,
    deepBlueChanceDivisor, deepBlueMinimumChanceOn, minDeepBlueChance, groupChance,
    amountMultiplier, Rat.max_def, Rat.min_def, mkGroup, mkItem, profileX1, profileX10,
    RateProfile.c4Default]
  try grind

theorem chance_overall150_yield_chance100 :
    (rewardGroupRoll .drop (mkGroup 150 false [mkItem 1060]) profileX1 10 10 [] (999 / 1000)).chance = 100 ∧
    (rewardGroupRoll .drop (mkGroup 150 false [mkItem 1060]) profileX1 10 10 [] (999 / 1000)).amountMultiplier = 3 / 2 := by
  simp +decide [rewardGroupRoll, adjustedGroupRate, groupRate, DropGroup.shape, hasAdenaId,
    deepBlueRule, highestAttackerLevel, deepBlueActiveOn, deepBlueLevelGapOf, deepBlueLevelGap,
    deepBluePenaltyPercent, deepBluePenaltyPerLevel, deepBlueChanceMultiplier,
    deepBlueChanceDivisor, deepBlueMinimumChanceOn, minDeepBlueChance, groupChance,
    amountMultiplier, Rat.max_def, Rat.min_def, mkGroup, mkItem, profileX1, profileX10,
    RateProfile.c4Default]
  try grind

/-- Preset x10 on a 50% group: chance is clamped to 100, the amount multiplier is
5 and items still use the base rate 10. -/
theorem chance_overall50_x10_clamped :
    (rewardGroupRoll .drop (mkGroup 50 false [mkItem 1060]) profileX10 10 10 [] (999 / 1000)).chance = 100 ∧
    (rewardGroupRoll .drop (mkGroup 50 false [mkItem 1060]) profileX10 10 10 [] (999 / 1000)).hit = true ∧
    (rewardGroupRoll .drop (mkGroup 50 false [mkItem 1060]) profileX10 10 10 [] (999 / 1000)).amountMultiplier = 5 ∧
    (rewardGroupRoll .drop (mkGroup 50 false [mkItem 1060]) profileX10 10 10 [] (999 / 1000)).itemRate = 10 := by
  simp +decide [rewardGroupRoll, adjustedGroupRate, groupRate, DropGroup.shape, hasAdenaId,
    deepBlueRule, highestAttackerLevel, deepBlueActiveOn, deepBlueLevelGapOf, deepBlueLevelGap,
    deepBluePenaltyPercent, deepBluePenaltyPerLevel, deepBlueChanceMultiplier,
    deepBlueChanceDivisor, deepBlueMinimumChanceOn, minDeepBlueChance, groupChance,
    amountMultiplier, Rat.max_def, Rat.min_def, mkGroup, mkItem, profileX1, profileX10,
    RateProfile.c4Default]
  try grind

/-- Epic groups ignore the preset (`epicDropChanceRate = 2`): chance 100,
amount multiplier 2 and item rate 2, not scaled by x10. -/
theorem chance_epic_x10_rate2_clamped :
    (rewardGroupRoll .drop (mkGroup 100 true [mkItem 6660]) ({ profileX10 with epicDrop := 2 }) 10 10 [] (999 / 1000)).chance = 100 ∧
    (rewardGroupRoll .drop (mkGroup 100 true [mkItem 6660]) ({ profileX10 with epicDrop := 2 }) 10 10 [] (999 / 1000)).hit = true ∧
    (rewardGroupRoll .drop (mkGroup 100 true [mkItem 6660]) ({ profileX10 with epicDrop := 2 }) 10 10 [] (999 / 1000)).amountMultiplier = 2 ∧
    (rewardGroupRoll .drop (mkGroup 100 true [mkItem 6660]) ({ profileX10 with epicDrop := 2 }) 10 10 [] (999 / 1000)).itemRate = 2 := by
  simp +decide [rewardGroupRoll, adjustedGroupRate, groupRate, DropGroup.shape, hasAdenaId,
    deepBlueRule, highestAttackerLevel, deepBlueActiveOn, deepBlueLevelGapOf, deepBlueLevelGap,
    deepBluePenaltyPercent, deepBluePenaltyPerLevel, deepBlueChanceMultiplier,
    deepBlueChanceDivisor, deepBlueMinimumChanceOn, minDeepBlueChance, groupChance,
    amountMultiplier, Rat.max_def, Rat.min_def, mkGroup, mkItem, profileX1, profileX10,
    RateProfile.c4Default]
  try grind

/-- Deep Blue Adena normalization: with preset x10 and gap 10, Adena chance is
`100 * (10 * 82/300) / 10 = 82/3`; the amount multiplier stays 10 and the item
rate is the base Adena rate 10. The 0.273333 roll is a hit and 0.2734 misses. -/
theorem chance_adena_x10_gap10 :
    (rewardGroupRoll .drop (mkGroup 100 false [mkItem 57]) profileX10 10 20 [] (273333 / 1000000)).chance = 82 / 3 ∧
    (rewardGroupRoll .drop (mkGroup 100 false [mkItem 57]) profileX10 10 20 [] (273333 / 1000000)).hit = true ∧
    (rewardGroupRoll .drop (mkGroup 100 false [mkItem 57]) profileX10 10 20 [] (273333 / 1000000)).amountMultiplier = 10 ∧
    (rewardGroupRoll .drop (mkGroup 100 false [mkItem 57]) profileX10 10 20 [] (273333 / 1000000)).itemRate = 10 ∧
    (rewardGroupRoll .drop (mkGroup 100 false [mkItem 57]) profileX10 10 20 [] (2734 / 10000)).hit = false := by
  simp +decide [rewardGroupRoll, adjustedGroupRate, groupRate, DropGroup.shape, hasAdenaId,
    deepBlueRule, highestAttackerLevel, deepBlueActiveOn, deepBlueLevelGapOf, deepBlueLevelGap,
    deepBluePenaltyPercent, deepBluePenaltyPerLevel, deepBlueChanceMultiplier,
    deepBlueChanceDivisor, deepBlueMinimumChanceOn, minDeepBlueChance, groupChance,
    amountMultiplier, Rat.max_def, Rat.min_def, mkGroup, mkItem, profileX1, profileX10,
    RateProfile.c4Default]
  try grind

/-- Non-Adena drop groups with preset x10 and gap 10: the item rate stays the
base rate 10, chance is clamped to 100 and the amount multiplier stays 10; the
x1 case has chance 82/3, amount multiplier 1 and item rate 1. -/
theorem chance_item_x10_gap10 :
    (rewardGroupRoll .drop (mkGroup 100 false [mkItem 1060]) profileX10 10 20 [] (999 / 1000)).chance = 100 ∧
    (rewardGroupRoll .drop (mkGroup 100 false [mkItem 1060]) profileX10 10 20 [] (999 / 1000)).hit = true ∧
    (rewardGroupRoll .drop (mkGroup 100 false [mkItem 1060]) profileX10 10 20 [] (999 / 1000)).amountMultiplier = 10 ∧
    (rewardGroupRoll .drop (mkGroup 100 false [mkItem 1060]) profileX10 10 20 [] (999 / 1000)).itemRate = 10 := by
  simp +decide [rewardGroupRoll, adjustedGroupRate, groupRate, DropGroup.shape, hasAdenaId,
    deepBlueRule, highestAttackerLevel, deepBlueActiveOn, deepBlueLevelGapOf, deepBlueLevelGap,
    deepBluePenaltyPercent, deepBluePenaltyPerLevel, deepBlueChanceMultiplier,
    deepBlueChanceDivisor, deepBlueMinimumChanceOn, minDeepBlueChance, groupChance,
    amountMultiplier, Rat.max_def, Rat.min_def, mkGroup, mkItem, profileX1, profileX10,
    RateProfile.c4Default]
  try grind

theorem chance_item_x1_gap10 :
    (rewardGroupRoll .drop (mkGroup 100 false [mkItem 1060]) profileX1 10 20 [] (2733 / 10000)).chance = 82 / 3 ∧
    (rewardGroupRoll .drop (mkGroup 100 false [mkItem 1060]) profileX1 10 20 [] (2733 / 10000)).hit = true ∧
    (rewardGroupRoll .drop (mkGroup 100 false [mkItem 1060]) profileX1 10 20 [] (2733 / 10000)).amountMultiplier = 1 ∧
    (rewardGroupRoll .drop (mkGroup 100 false [mkItem 1060]) profileX1 10 20 [] (2733 / 10000)).itemRate = 1 ∧
    (rewardGroupRoll .drop (mkGroup 100 false [mkItem 1060]) profileX1 10 20 [] (2734 / 10000)).hit = false := by
  simp +decide [rewardGroupRoll, adjustedGroupRate, groupRate, DropGroup.shape, hasAdenaId,
    deepBlueRule, highestAttackerLevel, deepBlueActiveOn, deepBlueLevelGapOf, deepBlueLevelGap,
    deepBluePenaltyPercent, deepBluePenaltyPerLevel, deepBlueChanceMultiplier,
    deepBlueChanceDivisor, deepBlueMinimumChanceOn, minDeepBlueChance, groupChance,
    amountMultiplier, Rat.max_def, Rat.min_def, mkGroup, mkItem, profileX1, profileX10,
    RateProfile.c4Default]
  try grind

/-- A higher-level non-last-hit attacker still drives the Deep Blue gap: the
chance and miss at killer 10 / attacker 20 equal the killer-20 case. -/
theorem chance_multi_attacker_gap10 :
    rewardGroupRoll .drop (mkGroup 100 false [mkItem 1060]) profileX1 10 10 [20] (2734 / 10000) =
      rewardGroupRoll .drop (mkGroup 100 false [mkItem 1060]) profileX1 10 20 [] (2734 / 10000) ∧
    (rewardGroupRoll .drop (mkGroup 100 false [mkItem 1060]) profileX1 10 10 [20] (2734 / 10000)).chance = 82 / 3 ∧
    (rewardGroupRoll .drop (mkGroup 100 false [mkItem 1060]) profileX1 10 10 [20] (2734 / 10000)).hit = false := by
  simp +decide [rewardGroupRoll, adjustedGroupRate, groupRate, DropGroup.shape, hasAdenaId,
    deepBlueRule, highestAttackerLevel, deepBlueActiveOn, deepBlueLevelGapOf, deepBlueLevelGap,
    deepBluePenaltyPercent, deepBluePenaltyPerLevel, deepBlueChanceMultiplier,
    deepBlueChanceDivisor, deepBlueMinimumChanceOn, minDeepBlueChance, groupChance,
    amountMultiplier, Rat.max_def, Rat.min_def, mkGroup, mkItem, profileX1, profileX10,
    RateProfile.c4Default]
  try grind

-- ## Item selection (`drop.item_selection`)

theorem nonNegOr_nonneg (value fallback : Rat) (hf : 0 ≤ fallback) :
    0 ≤ nonNegOr value fallback := by
  unfold nonNegOr
  split <;> assumption

theorem itemBaseChance_nonneg (overall : Rat) (chance : Option Rat) :
    0 ≤ itemBaseChance overall chance := by
  cases chance with
  | none =>
      unfold itemBaseChance
      simp
  | some c =>
      unfold itemBaseChance
      have h1 : (0 : Rat) ≤ max 0 overall := by grind
      have h2 : (0 : Rat) ≤ max 0 c := by grind
      have hprod : (0 : Rat) ≤ max 0 overall * max 0 c := Rat.mul_nonneg h1 h2
      have hdiv : (0 : Rat) ≤ (100 : Rat)⁻¹ := by grind
      rw [Rat.div_def]
      exact Rat.mul_nonneg hprod hdiv

theorem selectionWeight_bounds (overall : Rat) (chance : Option Rat) (itemRate : Rat) :
    0 ≤ selectionWeight overall chance itemRate ∧
      selectionWeight overall chance itemRate ≤ 100 := by
  unfold selectionWeight
  have hb : (0 : Rat) ≤ itemBaseChance overall chance := itemBaseChance_nonneg overall chance
  have hr : (0 : Rat) ≤ nonNegOr itemRate 1 := nonNegOr_nonneg itemRate 1 (by decide)
  have hp : (0 : Rat) ≤ itemBaseChance overall chance * nonNegOr itemRate 1 :=
    Rat.mul_nonneg hb hr
  constructor <;> grind

theorem weightedPairsAux_sum (items : List DropItem) (overall rate : Rat) (i : Nat) :
    ((weightedPairsAux overall rate items i).map Prod.snd).sum =
      (items.map (fun item => selectionWeight overall item.chance rate)).sum := by
  induction items generalizing i with
  | nil => rfl
  | cons item rest ih =>
      simp [weightedPairsAux, ih]

theorem selectDropItem_total_eq_sum (group : DropGroup) (itemRate u : Rat) :
    (selectDropItem group itemRate u).total = (groupWeights group itemRate).sum := by
  unfold selectDropItem weightedPairs groupWeights
  dsimp only
  rw [weightedPairsAux_sum]
  split <;> rfl

/-- A non-positive total weight selects nothing and consumes no selection draw. -/
theorem selectDropItem_no_draw_of_nonpos (group : DropGroup) (itemRate u : Rat)
    (h : (selectDropItem group itemRate u).total ≤ 0) :
    (selectDropItem group itemRate u).selectedIndex = none ∧
      (selectDropItem group itemRate u).rngDraws = 0 := by
  unfold selectDropItem at h ⊢
  dsimp only at h ⊢
  by_cases hp : 0 < ((weightedPairs group itemRate).map Prod.snd).sum
  · exfalso; grind
  · rw [if_neg hp]
    exact ⟨rfl, rfl⟩

/-- A positive total weight consumes exactly one selection draw. -/
theorem selectDropItem_draw_of_pos (group : DropGroup) (itemRate u : Rat)
    (h : 0 < (selectDropItem group itemRate u).total) :
    (selectDropItem group itemRate u).rngDraws = 1 := by
  unfold selectDropItem at h ⊢
  dsimp only at h ⊢
  by_cases hp : 0 < (weightedPairs group itemRate).map Prod.snd |>.sum
  · rw [if_pos hp]; rfl
  · exfalso; grind

theorem selection_known_values :
    (selectDropItem (mkGroup 100 false [mkItem 1060 (some 50), mkItem 1061 (some 50)]) 1 0).selectedIndex = some 0 ∧
    (selectDropItem (mkGroup 100 false [mkItem 1060 (some 50), mkItem 1061 (some 50)]) 1 (1/4)).selectedIndex = some 0 ∧
    (selectDropItem (mkGroup 100 false [mkItem 1060 (some 50), mkItem 1061 (some 50)]) 1 (1/2)).selectedIndex = some 1 ∧
    (selectDropItem (mkGroup 100 false [mkItem 1060 (some 50), mkItem 1061 (some 50)]) 1 (999/1000)).selectedIndex = some 1 ∧
    (selectDropItem (mkGroup 100 false [mkItem 1060 (some 10), mkItem 1061 (some 20), mkItem 1062 (some 70)]) 1 (1/20)).selectedIndex = some 0 ∧
    (selectDropItem (mkGroup 100 false [mkItem 1060 (some 10), mkItem 1061 (some 20), mkItem 1062 (some 70)]) 1 (3/10)).selectedIndex = some 2 ∧
    (selectDropItem (mkGroup 100 false [mkItem 1060 (some 10), mkItem 1061 (some 20), mkItem 1062 (some 70)]) 1 (999/1000)).selectedIndex = some 2 := by
  simp +decide [selectDropItem, weightedPairs, weightedPairsAux, selectionWeight, itemBaseChance,
    nonNegOr, groupWeights, weightedPick, weightedPickAux, lastPositiveIndex, mkGroup, mkItem,
    Rat.max_def, Rat.min_def]
  grind

theorem selection_caps_and_zero_weight :
    (selectDropItem (mkGroup 200 false [mkItem 1060 (some 50), mkItem 1061 (some 100)]) 1 (499/1000)).selectedIndex = some 0 ∧
    (selectDropItem (mkGroup 200 false [mkItem 1060 (some 50), mkItem 1061 (some 100)]) 1 (1/2)).selectedIndex = some 1 ∧
    (selectDropItem (mkGroup 100 false [mkItem 1060 (some 100), mkItem 1061 (some 100)]) 2 (3/4)).selectedIndex = some 1 ∧
    (selectDropItem (mkGroup 100 false [mkItem 1060 (some 0), mkItem 1061 (some 50), mkItem 1062 (some 50)]) 1 0).selectedIndex = some 1 ∧
    (selectDropItem (mkGroup 100 false [mkItem 1060 (some 0), mkItem 1061 (some 50), mkItem 1062 (some 50)]) 1 (999/1000)).selectedIndex = some 2 := by
  simp +decide [selectDropItem, weightedPairs, weightedPairsAux, selectionWeight, itemBaseChance,
    nonNegOr, groupWeights, weightedPick, weightedPickAux, lastPositiveIndex, mkGroup, mkItem,
    Rat.max_def, Rat.min_def]
  grind

theorem selection_zero_and_duplicate_cases :
    (selectDropItem (mkGroup 100 false [mkItem 1060 (some 0), mkItem 1061 (some 0)]) 1 (1/2)).selectedIndex = none ∧
    (selectDropItem (mkGroup 100 false [mkItem 1060 (some 0), mkItem 1061 (some 0)]) 1 (1/2)).rngDraws = 0 ∧
    (selectDropItem (mkGroup 0 false [mkItem 1060 (some 100)]) 1 (1/2)).selectedIndex = none ∧
    (selectDropItem (mkGroup 0 false [mkItem 1060 (some 100)]) 1 (1/2)).rngDraws = 0 ∧
    (selectDropItem (mkGroup 100 false [mkItem 1060 (some 100)]) 0 (1/2)).selectedIndex = none ∧
    (selectDropItem (mkGroup 100 false [mkItem 1060 (some 100)]) 0 (1/2)).rngDraws = 0 ∧
    (selectDropItem (mkGroup 100 false [mkItem 1060 (some 50), mkItem 1060 (some 50)]) 1 (1/4)).selectedIndex = some 0 ∧
    (selectDropItem (mkGroup 100 false [mkItem 1060 (some 50), mkItem 1060 (some 50)]) 1 (3/4)).selectedIndex = some 1 ∧
    (selectDropItem (mkGroup 100 false [mkItem 1060 (some 100)]) 1 (999/1000)).selectedIndex = some 0 := by
  simp +decide [selectDropItem, weightedPairs, weightedPairsAux, selectionWeight, itemBaseChance,
    nonNegOr, groupWeights, weightedPick, weightedPickAux, lastPositiveIndex, mkGroup, mkItem,
    Rat.max_def, Rat.min_def]
  grind

theorem selection_fractional_and_base_cap :
    (selectDropItem (mkGroup 50 false [mkItem 1060 (some 33), mkItem 1061 (some 67)]) 1 (33/100)).selectedIndex = some 1 ∧
    (selectDropItem (mkGroup 50 false [mkItem 1060 (some 33), mkItem 1061 (some 67)]) 1 (329/1000)).selectedIndex = some 0 ∧
    (selectDropItem (mkGroup 150 false [mkItem 1060 (some 100), mkItem 1061 (some 50)]) 1 (1/2)).selectedIndex = some 0 ∧
    (selectDropItem (mkGroup 150 false [mkItem 1060 (some 100), mkItem 1061 (some 50)]) 1 (1/2)).total = 175 ∧
    (selectDropItem (mkGroup 100 false [mkItem 1060 (some 50), mkItem 1061 (some 50)]) 1 0).weights = [50, 50] ∧
    (selectDropItem (mkGroup 100 false [mkItem 1060 (some 50), mkItem 1061 (some 50)]) 1 0).total = 100 := by
  simp +decide [selectDropItem, weightedPairs, weightedPairsAux, selectionWeight, itemBaseChance,
    nonNegOr, groupWeights, weightedPick, weightedPickAux, lastPositiveIndex, mkGroup, mkItem,
    Rat.max_def, Rat.min_def]
  grind

-- ## Drop amount roll (`drop.amount_roll`)

/-- When the scaled chance `max(100, baseChance * rate)` is exactly 100, the plan
has one guaranteed repeat and zero remainder. -/
theorem dropAmountPlan_le_hundred (overall : Rat) (chance : Option Rat) (itemRate : Rat)
    (rawMin rawMax : Rat)
    (h : itemBaseChance overall chance * nonNegOr itemRate 1 ≤ 100) :
    dropAmountPlan overall chance itemRate rawMin rawMax =
      { min := dropItemMin rawMin, max := dropItemMax rawMin rawMax,
        guaranteed := 1, remainder := 0 } := by
  dsimp only [dropAmountPlan]
  have hs : max 100 (itemBaseChance overall chance * nonNegOr itemRate 1) = 100 := by grind
  have hf : max 0 (jsFloor ((100 : Rat) / 100)) = 1 := by
    unfold jsFloor
    have h100 : (100 : Rat) / 100 = 1 := by grind
    rw [h100]
    decide
  have hf2 : (max 0 (jsFloor ((100 : Rat) / 100))).toNat = 1 := by
    rw [hf]; rfl
  have hr : (100 : Rat) - ((1 : Nat) : Rat) * 100 = 0 := by push_cast; grind
  rw [hs, hf2, hr]

theorem jsFloor_eq_of_bounds {x : Rat} {n : Int} (h1 : (n : Rat) ≤ x)
    (h2 : x < (n : Rat) + 1) : jsFloor x = n := by
  unfold jsFloor
  have ha : n ≤ x.floor := by rw [Rat.le_floor_iff]; exact h1
  have hb : x.floor < n + 1 := by rw [Rat.floor_lt_iff]; simpa using h2
  omega

@[simp] theorem jsFloor_299_100 : jsFloor (299 / 100 : Rat) = 2 :=
  jsFloor_eq_of_bounds (by grind) (by grind)

@[simp] theorem jsFloor_59_10 : jsFloor (59 / 10 : Rat) = 5 :=
  jsFloor_eq_of_bounds (by grind) (by grind)

theorem dropRepeats_floor_plan (lo hi : Nat) (r : Rat) (hr : 0 ≤ r) :
    dropRepeats { min := lo, max := hi, guaranteed := 1, remainder := 0 } r = 1 := by
  unfold dropRepeats
  have h : ¬ r * 100 < 0 := by grind
  simp [h]

theorem dropAmountDraws_floor_plan (lo hi : Nat) (r : Rat) (hr : 0 ≤ r) :
    dropAmountDraws { min := lo, max := hi, guaranteed := 1, remainder := 0 } r =
      1 + (if lo = hi then 0 else 1) := by
  unfold dropAmountDraws
  rw [dropRepeats_floor_plan lo hi r hr]

theorem rollDropAmount_floor_plan (lo hi : Nat) (r : Rat) (hr : 0 ≤ r) (rng : Nat → Rat) :
    rollDropAmount { min := lo, max := hi, guaranteed := 1, remainder := 0 } r rng =
      max 1 (if lo = hi then lo else rangeDraw lo hi (rng 0)) := by
  unfold rollDropAmount dropAmountBase
  rw [dropRepeats_floor_plan lo hi r hr]
  rw [show List.range 1 = [0] from rfl]
  simp [List.map, List.sum]

@[simp] theorem rangeDraw_3_5_half : rangeDraw 3 5 (1 / 2) = 4 := by
  unfold rangeDraw
  have hm : (1 / 2 : Rat) * ((5 - 3 + 1 : Nat) : Rat) = 3 / 2 := by push_cast; grind
  have hf : jsFloor ((1 / 2 : Rat) * ((5 - 3 + 1 : Nat) : Rat)) = 1 := by
    rw [hm]
    exact jsFloor_eq_of_bounds (by grind) (by grind)
  rw [hf]
  decide

@[simp] theorem rangeDraw_1_3_endpoint : rangeDraw 1 3 (999 / 1000) = 3 := by
  unfold rangeDraw
  have hm : (999 / 1000 : Rat) * ((3 - 1 + 1 : Nat) : Rat) = 2997 / 1000 := by push_cast; grind
  have hf : jsFloor ((999 / 1000 : Rat) * ((3 - 1 + 1 : Nat) : Rat)) = 2 := by
    rw [hm]
    exact jsFloor_eq_of_bounds (by grind) (by grind)
  rw [hf]
  decide

@[simp] theorem rangeDraw_2_5_three_quarters : rangeDraw 2 5 (3 / 4) = 5 := by
  unfold rangeDraw
  have hm : (3 / 4 : Rat) * ((5 - 2 + 1 : Nat) : Rat) = 3 := by push_cast; grind
  have hf : jsFloor ((3 / 4 : Rat) * ((5 - 2 + 1 : Nat) : Rat)) = 3 := by
    rw [hm]
    exact jsFloor_eq_of_bounds (by grind) (by grind)
  rw [hf]
  decide

@[simp] theorem rangeDraw_0_2_half : rangeDraw 0 2 (1 / 2) = 1 := by
  unfold rangeDraw
  have hm : (1 / 2 : Rat) * ((2 - 0 + 1 : Nat) : Rat) = 3 / 2 := by push_cast; grind
  have hf : jsFloor ((1 / 2 : Rat) * ((2 - 0 + 1 : Nat) : Rat)) = 1 := by
    rw [hm]
    exact jsFloor_eq_of_bounds (by grind) (by grind)
  rw [hf]
  decide

theorem amount_known_floor_plans :
    rollDropAmountWith (dropAmountPlan 100 none 1 7 7) [1/2] = (7, 1) ∧
    rollDropAmountWith (dropAmountPlan 100 none 2 7 7) [1/2] = (7, 1) ∧
    rollDropAmountWith (dropAmountPlan 100 none 50 1 1) [1/2] = (1, 1) ∧
    rollDropAmountWith (dropAmountPlan 100 none 1 5 5) [1/2] = (5, 1) ∧
    rollDropAmountWith (dropAmountPlan 100 none 1 0 0) [1/2] = (1, 1) ∧
    rollDropAmountWith (dropAmountPlan 100 none 1 0 2) [1/2, 1/2] = (1, 2) ∧
    rollDropAmountWith (dropAmountPlan 100 (some 33) 1 5 5) [1/2] = (5, 1) ∧
    rollDropAmountWith (dropAmountPlan 100 (some 50) 2 3 5) [1/2, 1/2] = (4, 2) ∧
    rollDropAmountWith (dropAmountPlan 100 none 1 (299 / 100) (59 / 10)) [1/2, 3/4] = (5, 2) ∧
    rollDropAmountWith (dropAmountPlan 100 none 1 1 3) [1/2, 999/1000] = (3, 2) := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · have hp : dropAmountPlan 100 none 1 7 7 = { min := 7, max := 7, guaranteed := 1, remainder := 0 } := by
      rw [dropAmountPlan_le_hundred 100 none 1 7 7 (by unfold itemBaseChance nonNegOr; grind)]
      simp [dropItemMin, dropItemMax, dropAmountFloor, jsFloor]; decide
    rw [hp]; simp [rollDropAmountWith, rollDropAmount, dropAmountBase, dropRepeats, dropAmountDraws, listHeadD0, listNthD0, jsFloor]; grind
  · have hp : dropAmountPlan 100 none 2 7 7 = { min := 7, max := 7, guaranteed := 1, remainder := 0 } := by
      rw [dropAmountPlan_le_hundred 100 none 2 7 7 (by unfold itemBaseChance nonNegOr; grind)]
      simp [dropItemMin, dropItemMax, dropAmountFloor, jsFloor]; decide
    rw [hp]; simp [rollDropAmountWith, rollDropAmount, dropAmountBase, dropRepeats, dropAmountDraws, listHeadD0, listNthD0, jsFloor]; grind
  · have hp : dropAmountPlan 100 none 50 1 1 = { min := 1, max := 1, guaranteed := 1, remainder := 0 } := by
      rw [dropAmountPlan_le_hundred 100 none 50 1 1 (by unfold itemBaseChance nonNegOr; grind)]
      simp [dropItemMin, dropItemMax, dropAmountFloor, jsFloor]; decide
    rw [hp]; simp [rollDropAmountWith, rollDropAmount, dropAmountBase, dropRepeats, dropAmountDraws, listHeadD0, listNthD0, jsFloor]; grind
  · have hp : dropAmountPlan 100 none 1 5 5 = { min := 5, max := 5, guaranteed := 1, remainder := 0 } := by
      rw [dropAmountPlan_le_hundred 100 none 1 5 5 (by unfold itemBaseChance nonNegOr; grind)]
      simp [dropItemMin, dropItemMax, dropAmountFloor, jsFloor]; decide
    rw [hp]; simp [rollDropAmountWith, rollDropAmount, dropAmountBase, dropRepeats, dropAmountDraws, listHeadD0, listNthD0, jsFloor]; grind
  · have hp : dropAmountPlan 100 none 1 0 0 = { min := 0, max := 0, guaranteed := 1, remainder := 0 } := by
      rw [dropAmountPlan_le_hundred 100 none 1 0 0 (by unfold itemBaseChance nonNegOr; grind)]
      simp [dropItemMin, dropItemMax, dropAmountFloor, jsFloor]; decide
    rw [hp]; simp [rollDropAmountWith, rollDropAmount, dropAmountBase, dropRepeats, dropAmountDraws, listHeadD0, listNthD0, jsFloor]; grind
  · have hp : dropAmountPlan 100 none 1 0 2 = { min := 0, max := 2, guaranteed := 1, remainder := 0 } := by
      rw [dropAmountPlan_le_hundred 100 none 1 0 2 (by unfold itemBaseChance nonNegOr; grind)]
      simp [dropItemMin, dropItemMax, dropAmountFloor, jsFloor]; decide
    rw [hp]; simp [rollDropAmountWith, rollDropAmount, dropAmountBase, dropRepeats, dropAmountDraws, listHeadD0, listNthD0, jsFloor]; grind
  · have hp : dropAmountPlan 100 (some 33) 1 5 5 = { min := 5, max := 5, guaranteed := 1, remainder := 0 } := by
      rw [dropAmountPlan_le_hundred 100 (some 33) 1 5 5 (by unfold itemBaseChance nonNegOr; grind)]
      simp [dropItemMin, dropItemMax, dropAmountFloor, jsFloor]; decide
    rw [hp]; simp [rollDropAmountWith, rollDropAmount, dropAmountBase, dropRepeats, dropAmountDraws, listHeadD0, listNthD0, jsFloor]; grind
  · have hp : dropAmountPlan 100 (some 50) 2 3 5 = { min := 3, max := 5, guaranteed := 1, remainder := 0 } := by
      rw [dropAmountPlan_le_hundred 100 (some 50) 2 3 5 (by unfold itemBaseChance nonNegOr; grind)]
      simp [dropItemMin, dropItemMax, dropAmountFloor, jsFloor]; decide
    rw [hp]; simp [rollDropAmountWith, rollDropAmount, dropAmountBase, dropRepeats, dropAmountDraws, listHeadD0, listNthD0, jsFloor]; grind
  · have hp : dropAmountPlan 100 none 1 299/100 59/10 = { min := 2, max := 5, guaranteed := 1, remainder := 0 } := by
      rw [dropAmountPlan_le_hundred 100 none 1 (299 / 100) (59 / 10) (by unfold itemBaseChance nonNegOr; grind)]
      simp [dropItemMin, dropItemMax, dropAmountFloor, jsFloor]; decide
    rw [hp]; simp [rollDropAmountWith, rollDropAmount, dropAmountBase, dropRepeats, dropAmountDraws, listHeadD0, listNthD0, jsFloor]; grind
  · have hp : dropAmountPlan 100 none 1 1 3 = { min := 1, max := 3, guaranteed := 1, remainder := 0 } := by
      rw [dropAmountPlan_le_hundred 100 none 1 1 3 (by unfold itemBaseChance nonNegOr; grind)]
      simp [dropItemMin, dropItemMax, dropAmountFloor, jsFloor]; decide
    rw [hp]; simp [rollDropAmountWith, rollDropAmount, dropAmountBase, dropRepeats, dropAmountDraws, listHeadD0, listNthD0, jsFloor]; grind

end C4Spec.Proofs.Drops
