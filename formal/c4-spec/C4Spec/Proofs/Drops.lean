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
      rw [Rat.div_def]
      exact Rat.mul_nonneg (by grind : (0 : Rat) ≤ max 0 overall * 0) (by grind)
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
  by_cases hp : 0 < ((weightedPairs group itemRate).map Prod.snd).sum
  · rw [if_pos hp]
  · exfalso; grind

macro "sel_go" : tactic => `(tactic| (
  simp +decide [selectDropItem, weightedPairs, weightedPairsAux, selectionWeight, itemBaseChance,
    nonNegOr, groupWeights, weightedPick, weightedPickAux, lastPositiveIndex, mkGroup, mkItem,
    Rat.max_def, Rat.min_def]
  grind))

theorem selection_known_values :
    (selectDropItem (mkGroup 100 false [mkItem 1060 (some 50), mkItem 1061 (some 50)]) 1 0).selectedIndex = some 0 ∧
    (selectDropItem (mkGroup 100 false [mkItem 1060 (some 50), mkItem 1061 (some 50)]) 1 (1/4)).selectedIndex = some 0 ∧
    (selectDropItem (mkGroup 100 false [mkItem 1060 (some 50), mkItem 1061 (some 50)]) 1 (1/2)).selectedIndex = some 1 ∧
    (selectDropItem (mkGroup 100 false [mkItem 1060 (some 50), mkItem 1061 (some 50)]) 1 (999/1000)).selectedIndex = some 1 ∧
    (selectDropItem (mkGroup 100 false [mkItem 1060 (some 10), mkItem 1061 (some 20), mkItem 1062 (some 70)]) 1 (1/20)).selectedIndex = some 0 ∧
    (selectDropItem (mkGroup 100 false [mkItem 1060 (some 10), mkItem 1061 (some 20), mkItem 1062 (some 70)]) 1 (3/10)).selectedIndex = some 2 ∧
    (selectDropItem (mkGroup 100 false [mkItem 1060 (some 10), mkItem 1061 (some 20), mkItem 1062 (some 70)]) 1 (999/1000)).selectedIndex = some 2 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_⟩ <;> sel_go

theorem selection_caps_and_zero_weight :
    (selectDropItem (mkGroup 200 false [mkItem 1060 (some 50), mkItem 1061 (some 100)]) 1 (499/1000)).selectedIndex = some 0 ∧
    (selectDropItem (mkGroup 200 false [mkItem 1060 (some 50), mkItem 1061 (some 100)]) 1 (1/2)).selectedIndex = some 1 ∧
    (selectDropItem (mkGroup 100 false [mkItem 1060 (some 100), mkItem 1061 (some 100)]) 2 (3/4)).selectedIndex = some 1 ∧
    (selectDropItem (mkGroup 100 false [mkItem 1060 (some 0), mkItem 1061 (some 50), mkItem 1062 (some 50)]) 1 0).selectedIndex = some 1 ∧
    (selectDropItem (mkGroup 100 false [mkItem 1060 (some 0), mkItem 1061 (some 50), mkItem 1062 (some 50)]) 1 (999/1000)).selectedIndex = some 2 := by
  refine ⟨?_, ?_, ?_, ?_, ?_⟩ <;> sel_go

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
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩ <;> sel_go

theorem selection_fractional_and_base_cap :
    (selectDropItem (mkGroup 50 false [mkItem 1060 (some 33), mkItem 1061 (some 67)]) 1 (33/100)).selectedIndex = some 1 ∧
    (selectDropItem (mkGroup 50 false [mkItem 1060 (some 33), mkItem 1061 (some 67)]) 1 (329/1000)).selectedIndex = some 0 ∧
    (selectDropItem (mkGroup 150 false [mkItem 1060 (some 100), mkItem 1061 (some 50)]) 1 (1/2)).selectedIndex = some 0 ∧
    (selectDropItem (mkGroup 150 false [mkItem 1060 (some 100), mkItem 1061 (some 50)]) 1 (1/2)).total = 175 ∧
    (selectDropItem (mkGroup 100 false [mkItem 1060 (some 50), mkItem 1061 (some 50)]) 1 0).weights = [50, 50] ∧
    (selectDropItem (mkGroup 100 false [mkItem 1060 (some 50), mkItem 1061 (some 50)]) 1 0).total = 100 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_⟩ <;> sel_go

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

@[simp]
theorem jsFloor_299_100 : jsFloor (299 / 100 : Rat) = 2 :=
  jsFloor_eq_of_bounds (by grind) (by grind)

@[simp]
theorem jsFloor_59_10 : jsFloor (59 / 10 : Rat) = 5 :=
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

@[simp]
theorem rangeDraw_3_5_half : rangeDraw 3 5 (1 / 2) = 4 := by
  unfold rangeDraw
  have hm : (1 / 2 : Rat) * ((5 - 3 + 1 : Nat) : Rat) = 3 / 2 := by push_cast; grind
  have hf : jsFloor ((1 / 2 : Rat) * ((5 - 3 + 1 : Nat) : Rat)) = 1 := by
    rw [hm]
    exact jsFloor_eq_of_bounds (by grind) (by grind)
  rw [hf]
  decide

@[simp]
theorem rangeDraw_1_3_endpoint : rangeDraw 1 3 (999 / 1000) = 3 := by
  unfold rangeDraw
  have hm : (999 / 1000 : Rat) * ((3 - 1 + 1 : Nat) : Rat) = 2997 / 1000 := by push_cast; grind
  have hf : jsFloor ((999 / 1000 : Rat) * ((3 - 1 + 1 : Nat) : Rat)) = 2 := by
    rw [hm]
    exact jsFloor_eq_of_bounds (by grind) (by grind)
  rw [hf]
  decide

@[simp]
theorem rangeDraw_2_5_three_quarters : rangeDraw 2 5 (3 / 4) = 5 := by
  unfold rangeDraw
  have hm : (3 / 4 : Rat) * ((5 - 2 + 1 : Nat) : Rat) = 3 := by push_cast; grind
  have hf : jsFloor ((3 / 4 : Rat) * ((5 - 2 + 1 : Nat) : Rat)) = 3 := by
    rw [hm]
    exact jsFloor_eq_of_bounds (by grind) (by grind)
  rw [hf]
  decide

@[simp]
theorem rangeDraw_0_2_half : rangeDraw 0 2 (1 / 2) = 1 := by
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
    rw [hp]; dsimp only [rollDropAmountWith]; simp only [listHeadD0]
    rw [rollDropAmount_floor_plan 7 7 (1/2) (by grind) (fun i => listNthD0 [1/2] (i + 1))]
    rw [dropAmountDraws_floor_plan 7 7 (1/2) (by grind)]
    simp [Rat.max_def]
  · have hp : dropAmountPlan 100 none 2 7 7 = { min := 7, max := 7, guaranteed := 1, remainder := 0 } := by
      rw [dropAmountPlan_le_hundred 100 none 2 7 7 (by unfold itemBaseChance nonNegOr; grind)]
      simp [dropItemMin, dropItemMax, dropAmountFloor, jsFloor]; decide
    rw [hp]; dsimp only [rollDropAmountWith]; simp only [listHeadD0]
    rw [rollDropAmount_floor_plan 7 7 (1/2) (by grind) (fun i => listNthD0 [1/2] (i + 1))]
    rw [dropAmountDraws_floor_plan 7 7 (1/2) (by grind)]
    simp [Rat.max_def]
  · have hp : dropAmountPlan 100 none 50 1 1 = { min := 1, max := 1, guaranteed := 1, remainder := 0 } := by
      rw [dropAmountPlan_le_hundred 100 none 50 1 1 (by unfold itemBaseChance nonNegOr; grind)]
      simp [dropItemMin, dropItemMax, dropAmountFloor, jsFloor]; decide
    rw [hp]; dsimp only [rollDropAmountWith]; simp only [listHeadD0]
    rw [rollDropAmount_floor_plan 1 1 (1/2) (by grind) (fun i => listNthD0 [1/2] (i + 1))]
    rw [dropAmountDraws_floor_plan 1 1 (1/2) (by grind)]
    simp [Rat.max_def]
  · have hp : dropAmountPlan 100 none 1 5 5 = { min := 5, max := 5, guaranteed := 1, remainder := 0 } := by
      rw [dropAmountPlan_le_hundred 100 none 1 5 5 (by unfold itemBaseChance nonNegOr; grind)]
      simp [dropItemMin, dropItemMax, dropAmountFloor, jsFloor]; decide
    rw [hp]; dsimp only [rollDropAmountWith]; simp only [listHeadD0]
    rw [rollDropAmount_floor_plan 5 5 (1/2) (by grind) (fun i => listNthD0 [1/2] (i + 1))]
    rw [dropAmountDraws_floor_plan 5 5 (1/2) (by grind)]
    simp [Rat.max_def]
  · have hp : dropAmountPlan 100 none 1 0 0 = { min := 0, max := 0, guaranteed := 1, remainder := 0 } := by
      rw [dropAmountPlan_le_hundred 100 none 1 0 0 (by unfold itemBaseChance nonNegOr; grind)]
      simp [dropItemMin, dropItemMax, dropAmountFloor, jsFloor]; decide
    rw [hp]; dsimp only [rollDropAmountWith]; simp only [listHeadD0]
    rw [rollDropAmount_floor_plan 0 0 (1/2) (by grind) (fun i => listNthD0 [1/2] (i + 1))]
    rw [dropAmountDraws_floor_plan 0 0 (1/2) (by grind)]
    simp [Rat.max_def]
  · have hp : dropAmountPlan 100 none 1 0 2 = { min := 0, max := 2, guaranteed := 1, remainder := 0 } := by
      rw [dropAmountPlan_le_hundred 100 none 1 0 2 (by unfold itemBaseChance nonNegOr; grind)]
      simp [dropItemMin, dropItemMax, dropAmountFloor, jsFloor]; decide
    rw [hp]; dsimp only [rollDropAmountWith]; simp only [listHeadD0]
    rw [rollDropAmount_floor_plan 0 2 (1/2) (by grind) (fun i => listNthD0 [1/2, 1/2] (i + 1))]
    rw [dropAmountDraws_floor_plan 0 2 (1/2) (by grind)]
    simp [rangeDraw_0_2_half, listNthD0, Rat.max_def]
  · have hp : dropAmountPlan 100 (some 33) 1 5 5 = { min := 5, max := 5, guaranteed := 1, remainder := 0 } := by
      rw [dropAmountPlan_le_hundred 100 (some 33) 1 5 5 (by unfold itemBaseChance nonNegOr; grind)]
      simp [dropItemMin, dropItemMax, dropAmountFloor, jsFloor]; decide
    rw [hp]; dsimp only [rollDropAmountWith]; simp only [listHeadD0]
    rw [rollDropAmount_floor_plan 5 5 (1/2) (by grind) (fun i => listNthD0 [1/2] (i + 1))]
    rw [dropAmountDraws_floor_plan 5 5 (1/2) (by grind)]
    simp [Rat.max_def]
  · have hp : dropAmountPlan 100 (some 50) 2 3 5 = { min := 3, max := 5, guaranteed := 1, remainder := 0 } := by
      rw [dropAmountPlan_le_hundred 100 (some 50) 2 3 5 (by unfold itemBaseChance nonNegOr; grind)]
      simp [dropItemMin, dropItemMax, dropAmountFloor, jsFloor]; decide
    rw [hp]; dsimp only [rollDropAmountWith]; simp only [listHeadD0]
    rw [rollDropAmount_floor_plan 3 5 (1/2) (by grind) (fun i => listNthD0 [1/2, 1/2] (i + 1))]
    rw [dropAmountDraws_floor_plan 3 5 (1/2) (by grind)]
    simp [rangeDraw_3_5_half, listNthD0, Rat.max_def]
  · have hp : dropAmountPlan 100 none 1 (299 / 100) (59 / 10) = { min := 2, max := 5, guaranteed := 1, remainder := 0 } := by
      rw [dropAmountPlan_le_hundred 100 none 1 (299 / 100) (59 / 10) (by unfold itemBaseChance nonNegOr; grind)]
      simp only [dropItemMin, dropItemMax, dropAmountFloor, jsFloor_299_100, jsFloor_59_10]
      decide
    rw [hp]; dsimp only [rollDropAmountWith]; simp only [listHeadD0]
    rw [rollDropAmount_floor_plan 2 5 (1/2) (by grind) (fun i => listNthD0 [1/2, 3/4] (i + 1))]
    rw [dropAmountDraws_floor_plan 2 5 (1/2) (by grind)]
    simp [rangeDraw_2_5_three_quarters, listNthD0, Rat.max_def]
  · have hp : dropAmountPlan 100 none 1 1 3 = { min := 1, max := 3, guaranteed := 1, remainder := 0 } := by
      rw [dropAmountPlan_le_hundred 100 none 1 1 3 (by unfold itemBaseChance nonNegOr; grind)]
      simp [dropItemMin, dropItemMax, dropAmountFloor, jsFloor]; decide
    rw [hp]; dsimp only [rollDropAmountWith]; simp only [listHeadD0]
    rw [rollDropAmount_floor_plan 1 3 (1/2) (by grind) (fun i => listNthD0 [1/2, 999/1000] (i + 1))]
    rw [dropAmountDraws_floor_plan 1 3 (1/2) (by grind)]
    simp [rangeDraw_1_3_endpoint, listNthD0, Rat.max_def]

-- ## Ground scatter, instance split and reward-roll guards (`drop.ground_scatter_and_instances`)

theorem dropInstances_conservation (stackable : Bool) (amount : Nat) :
    dropInstances stackable amount * dropInstanceAmount stackable amount = amount := by
  cases stackable <;> simp [dropInstances, dropInstanceAmount]

theorem dropInstances_known_values :
    dropInstances true 1 = 1 ∧ dropInstanceAmount true 1 = 1 ∧
    dropInstances true 50 = 1 ∧ dropInstanceAmount true 50 = 50 ∧
    dropInstances true 1000 = 1 ∧ dropInstanceAmount true 1000 = 1000 ∧
    dropInstances false 1 = 1 ∧ dropInstanceAmount false 1 = 1 ∧
    dropInstances false 3 = 3 ∧ dropInstanceAmount false 3 = 1 := by
  decide

/-- Native scatter draws angle then radius; JS reference draws radius then angle.
The same two independent uniform draws are consumed in swapped positions. -/
theorem scatterDraws_swap (u1 u2 : Rat) :
    scatterDraws .jsRadiusAngle u1 u2 = (u2, u1) ∧
    scatterDraws .nativeAngleRadius u1 u2 = (u1, u2) := by
  simp [scatterDraws]

theorem scatterDraws_known :
    scatterDraws .nativeAngleRadius (1/4) (999/1000) = (1/4, 999/1000) ∧
    scatterDraws .jsRadiusAngle (999/1000) 0 = (0, 999/1000) := by
  simp [scatterDraws]

theorem jsRound_mem_of_mem {x : Rat} (h1 : -50 ≤ x) (h2 : x ≤ 50) :
    -(50 : Int) ≤ jsRound x ∧ jsRound x ≤ 50 := by
  unfold jsRound
  constructor
  · have h : (-50 : Int) ≤ Rat.floor (x + 1 / 2) := by
      rw [Rat.le_floor_iff]
      push_cast
      grind
    exact h
  · have h : Rat.floor (x + 1 / 2) < (51 : Int) := by
      rw [Rat.floor_lt_iff]
      push_cast
      grind
    omega

/-- A circle projection bounded by the scatter radius gives integer-rounded
offsets within `[-50, 50]` (f64 `cos`/`sin`/`sqrt` and the exact oracle-vector
coordinates are pinned by `drop-instances.json`). -/
theorem scatterOffset_bounds {cosRadius sinRadius : Rat}
    (h1 : -50 ≤ cosRadius) (h2 : cosRadius ≤ 50)
    (h3 : -50 ≤ sinRadius) (h4 : sinRadius ≤ 50) :
    scatterWithinBounds (scatterOffset cosRadius sinRadius) := by
  unfold scatterWithinBounds scatterOffset
  exact ⟨(jsRound_mem_of_mem h1 h2).1, (jsRound_mem_of_mem h1 h2).2,
    (jsRound_mem_of_mem h3 h4).1, (jsRound_mem_of_mem h3 h4).2⟩

/-- Reward-roll guard: only attackable NPCs roll and a corpse rolls once. -/
theorem rollsRewards_iff (attackable alreadyRolled killerAlive : Bool) :
    rollsRewards attackable alreadyRolled killerAlive = true ↔
      attackable = true ∧ alreadyRolled = false := by
  cases attackable <;> cases alreadyRolled <;> simp [rollsRewards]

theorem rollsRewards_known_values :
    rollsRewards true false true = true ∧
    rollsRewards true false false = true ∧
    rollsRewards true true true = false ∧
    rollsRewards false false true = false := by
  decide

/-- A dead killer still receives ground drops: the guard does not depend on the
killer's liveness. -/
theorem rollsRewards_killer_independent (attackable alreadyRolled : Bool) :
    rollsRewards attackable alreadyRolled false =
      rollsRewards attackable alreadyRolled true := rfl

-- ## Karma PK-death item drop (`death.karma_item_drop`)

theorem pkDropEnabled_iff (karma pk : Int) :
    pkDropEnabled karma pk = true ↔ 0 < karma ∧ 6 ≤ pk := by
  unfold pkDropEnabled
  simp [Bool.and_eq_true, decide_eq_true_eq]

theorem pkDropEnabled_known_values :
    pkDropEnabled 0 6 = false ∧ pkDropEnabled 1 5 = false ∧
    pkDropEnabled 1 6 = true ∧ pkDropEnabled 240 6 = true ∧
    pkDropEnabled 240 5 = false ∧ pkDropEnabled (-5) 6 = false ∧
    pkDropEnabled 240 7 = true := by
  decide

/-- Full enablement guard: siege/arena and PvP-zone-with-playable-killer
exemptions always block the karma drop; the either-direction clan-war guard
only blocks the non-karma branch, so a chaotic victim still rolls. -/
theorem pkDeathDropAllowed_iff (karma pk : Int) (guards : PkDeathDropGuards) :
    pkDeathDropAllowed karma pk guards = true ↔
      guards.siegeOrArena = false ∧ guards.pvpZoneWithPlayableKiller = false ∧
      ¬(guards.clanWarEitherDirection = true ∧ karma ≤ 0) ∧
      0 < karma ∧ 6 ≤ pk := by
  unfold pkDeathDropAllowed pkDropEnabled
  cases guards.siegeOrArena <;> cases guards.pvpZoneWithPlayableKiller <;>
    cases guards.clanWarEitherDirection <;>
    simp [Bool.and_eq_true, decide_eq_true_eq] <;> grind

theorem pkDeathDropAllowed_known_values :
    pkDeathDropAllowed 240 6 {} = true ∧
    pkDeathDropAllowed 240 6 { siegeOrArena := true } = false ∧
    pkDeathDropAllowed 240 6 { pvpZoneWithPlayableKiller := true } = false ∧
    pkDeathDropAllowed 240 6 { clanWarEitherDirection := true } = true ∧
    pkDeathDropAllowed 0 6 { clanWarEitherDirection := true } = false ∧
    pkDeathDropAllowed 240 5 {} = false ∧
    pkDeathDropAllowed 0 6 {} = false ∧
    pkDeathDropAllowed 240 6 ({ siegeOrArena := true, pvpZoneWithPlayableKiller := true, clanWarEitherDirection := true } : PkDeathDropGuards) = false := by
  decide

theorem pkDropConfiguredChance_none : pkDropConfiguredChance none = 7 / 10 := by
  unfold pkDropConfiguredChance pkDropDefaultChance; rfl

theorem pkDropConfiguredChance_in_range {c : Rat} (h0 : 0 ≤ c) (h1 : c ≤ 1) :
    pkDropConfiguredChance (some c) = c := by
  unfold pkDropConfiguredChance
  simp [h0, h1]

theorem pkDropConfiguredChance_fallback {c : Rat} (h : ¬(0 ≤ c ∧ c ≤ 1)) :
    pkDropConfiguredChance (some c) = 7 / 10 := by
  unfold pkDropConfiguredChance pkDropDefaultChance
  simp [h]

theorem pkDropConfiguredChance_known_values :
    pkDropConfiguredChance none = 7 / 10 ∧
    pkDropConfiguredChance (some (7 / 10)) = 7 / 10 ∧
    pkDropConfiguredChance (some 0) = 0 ∧
    pkDropConfiguredChance (some 1) = 1 ∧
    pkDropConfiguredChance (some (2 / 5)) = 2 / 5 ∧
    pkDropConfiguredChance (some (-1 / 10)) = 7 / 10 ∧
    pkDropConfiguredChance (some (11 / 10)) = 7 / 10 := by
  refine ⟨pkDropConfiguredChance_none, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · rw [pkDropConfiguredChance_in_range (by grind) (by grind)]
  · rw [pkDropConfiguredChance_in_range (by grind) (by grind)]
  · rw [pkDropConfiguredChance_in_range (by grind) (by grind)]
  · rw [pkDropConfiguredChance_in_range (by grind) (by grind)]
  · rw [pkDropConfiguredChance_fallback (by grind)]
  · rw [pkDropConfiguredChance_fallback (by grind)]

theorem pkDropItemChance_known_values :
    pkDropItemChance false false = 1 / 2 ∧ pkDropItemChance false true = 1 / 2 ∧
    pkDropItemChance true false = 2 / 5 ∧ pkDropItemChance true true = 1 / 10 := by
  simp [pkDropItemChance]

theorem pkDropEligible_known_values :
    pkDropEligible { selfId := 1060, kind := .normal, amount := 1 } = true ∧
    pkDropEligible { selfId := 51, kind := .normal, amount := 1 } = true ∧
    pkDropEligible { selfId := 57, kind := .normal, amount := 1 } = false ∧
    pkDropEligible { selfId := 5575, kind := .normal, amount := 1 } = false ∧
    pkDropEligible { selfId := 6611, kind := .normal, amount := 1 } = false ∧
    pkDropEligible { selfId := 6621, kind := .normal, amount := 1 } = false ∧
    pkDropEligible { selfId := 5789, kind := .normal, amount := 1 } = false ∧
    pkDropEligible { selfId := 5790, kind := .normal, amount := 1 } = false ∧
    pkDropEligible { selfId := 1146, kind := .normal, amount := 1 } = false ∧
    pkDropEligible { selfId := 1060, kind := .quest, amount := 1 } = false ∧
    pkDropEligible { selfId := 1060, kind := .shadow, amount := 1 } = false ∧
    pkDropEligible { selfId := 1060, kind := .hero, amount := 1 } = false ∧
    pkDropEligible { selfId := 1060, kind := .normal, amount := 1, isQuest := true } = false ∧
    pkDropEligible { selfId := 1060, kind := .normal, amount := 1, isStarter := true } = false ∧
    pkDropEligible { selfId := 1060, kind := .normal, amount := 1, isNewbie := true } = false ∧
    pkDropEligible { selfId := 1060, kind := .normal, amount := 1, droppable := false } = false ∧
    pkDropEligible { selfId := 1060, kind := .normal, amount := 1, petLocked := true } = false ∧
    pkDropEligible { selfId := 1060, kind := .normal, amount := 0 } = false ∧
    pkDropEligible { selfId := 0, kind := .normal, amount := 1 } = false := by
  decide

macro "pk_eval" : tactic => `(tactic| (
  simp [rollPkDropPlan, pkDropAux, pkDropItemChance, pkDropMaxDrops, List.replicate]
  all_goals grind))

theorem rollPkDropPlan_known_values :
    rollPkDropPlan [] (7 / 10) [7 / 10, 0, 0, 0] = ([], 0) ∧
    rollPkDropPlan [{ equipped := false, isWeapon := false }] (7 / 10) [7 / 10] = ([], 1) ∧
    rollPkDropPlan [{ equipped := false, isWeapon := false }, { equipped := true, isWeapon := false }]
      (7 / 10) [69 / 100, 49 / 100, 39 / 100] = ([0, 1], 3) ∧
    rollPkDropPlan [{ equipped := false, isWeapon := false }, { equipped := true, isWeapon := true },
      { equipped := true, isWeapon := false }] (7 / 10)
      [69 / 100, 49 / 100, 1 / 10, 39 / 100] = ([0, 2], 4) := by
  refine ⟨?_, ?_, ?_, ?_⟩ <;> pk_eval

theorem pkDropAux_length_le (cands : List PkDropCandidate) (index : Nat)
    (draws : List Rat) (picks : List Nat) (used : Nat)
    (hp : picks.length ≤ pkDropMaxDrops) :
    (pkDropAux cands index draws picks used).1.length ≤ pkDropMaxDrops := by
  induction cands generalizing index draws picks used with
  | nil => simpa [pkDropAux] using hp
  | cons c rest ih =>
      rw [pkDropAux]
      by_cases hmax : pkDropMaxDrops ≤ picks.length
      · rw [if_pos hmax]; exact hp
      · rw [if_neg hmax]
        have hlt : picks.length < pkDropMaxDrops := by
          unfold pkDropMaxDrops at hmax ⊢; omega
        apply ih
        by_cases hdec : decide (draws.headD 0 < pkDropItemChance c.equipped c.isWeapon) = true
        · rw [if_pos hdec]
          rw [List.length_append]
          simp only [List.length_singleton]
          unfold pkDropMaxDrops at hlt ⊢; omega
        · rw [if_neg hdec]
          exact hp

theorem rollPkDropPlan_length_le (candidates : List PkDropCandidate) (dropChance : Rat)
    (draws : List Rat) :
    (rollPkDropPlan candidates dropChance draws).1.length ≤ pkDropMaxDrops := by
  unfold rollPkDropPlan
  split
  · simp
  · rename_i hne
    split
    · exact pkDropAux_length_le candidates 0 _ [] 1 (by decide)
    · simp

theorem rollPkDropPlan_empty (dropChance : Rat) (draws : List Rat) :
    rollPkDropPlan [] dropChance draws = ([], 0) := rfl

-- ## Deferred C4 non-karma NPC-killer item drop (`death.npc_kill_item_drop`)

theorem deathDropBranch_player (level : Nat) (g : NpcDropGuards) :
    deathDropBranch .player level g = .karma := rfl

theorem deathDropBranch_none (level : Nat) (g : NpcDropGuards) :
    deathDropBranch .none level g = .none := rfl

theorem deathDropBranch_npc_iff (level : Nat) (g : NpcDropGuards) :
    deathDropBranch .npc level g = .npcNonKarma ↔
      g.gm = false ∧ g.mutualClanWar = false ∧ g.pvpZonePlayableKiller = false ∧
      g.festival = false ∧ g.luckyVsRaid = false ∧ 5 ≤ level := by
  unfold deathDropBranch npcDropMinLevelExclusive
  cases g.gm <;> cases g.mutualClanWar <;> cases g.pvpZonePlayableKiller <;>
    cases g.festival <;> cases g.luckyVsRaid <;>
    simp <;> omega

theorem deathDropBranch_npc_guards_none (level : Nat) (g : NpcDropGuards)
    (h : g.gm = true ∨ g.mutualClanWar = true ∨ g.pvpZonePlayableKiller = true ∨
      g.festival = true ∨ g.luckyVsRaid = true) :
    deathDropBranch .npc level g = .none := by
  unfold deathDropBranch
  rcases h with h | h | h | h | h <;> simp [h]

theorem deathDropBranch_npc_level_exempt {level : Nat} (g : NpcDropGuards)
    (h : level ≤ 4) : deathDropBranch .npc level g = .none := by
  unfold deathDropBranch npcDropMinLevelExclusive
  by_cases hg : g.gm || g.mutualClanWar || g.pvpZonePlayableKiller || g.festival || g.luckyVsRaid
  · simp [hg]
  · simp [hg, h]

theorem deathDropBranch_known_values :
    deathDropBranch .npc 20 {} = .npcNonKarma ∧
    deathDropBranch .npc 4 {} = .none ∧
    deathDropBranch .npc 5 {} = .npcNonKarma ∧
    deathDropBranch .npc 20 { mutualClanWar := true } = .none ∧
    deathDropBranch .npc 20 { festival := true } = .none ∧
    deathDropBranch .npc 20 { luckyVsRaid := true } = .none ∧
    deathDropBranch .npc 20 { gm := true } = .none ∧
    deathDropBranch .npc 20 { pvpZonePlayableKiller := true } = .none ∧
    deathDropBranch .player 20 {} = .karma ∧
    deathDropBranch .none 20 {} = .none := by
  decide

macro "npc_eval" : tactic => `(tactic| (
  simp [rollNpcKillDrop, deathDropBranch, npcDropAux, npcDropItemChancePct, npcDropRatePct,
    npcDropLimit, npcDropMinLevelExclusive]
  all_goals grind))

theorem rollNpcKillDrop_known_values :
    rollNpcKillDrop .npc 20 {} [{ itemId := 100, eligible := true, equipped := false, isWeapon := false }]
      [1 / 200, 1 / 10] = { branch := .npcNonKarma, dropRollHit := true, dropped := [100], rngDraws := 2 } ∧
    rollNpcKillDrop .npc 20 {} [{ itemId := 100, eligible := true, equipped := false, isWeapon := false }]
      [1 / 200, 7 / 10] = { branch := .npcNonKarma, dropRollHit := true, dropped := [], rngDraws := 2 } ∧
    rollNpcKillDrop .npc 20 {} [{ itemId := 101, eligible := true, equipped := true, isWeapon := false }]
      [1 / 200, 2 / 10] = { branch := .npcNonKarma, dropRollHit := true, dropped := [101], rngDraws := 2 } ∧
    rollNpcKillDrop .npc 20 {} [{ itemId := 102, eligible := true, equipped := true, isWeapon := true }]
      [1 / 200, 4 / 100] = { branch := .npcNonKarma, dropRollHit := true, dropped := [102], rngDraws := 2 } ∧
    rollNpcKillDrop .npc 20 {} [{ itemId := 102, eligible := true, equipped := true, isWeapon := true }]
      [1 / 200, 5 / 100] = { branch := .npcNonKarma, dropRollHit := true, dropped := [], rngDraws := 2 } ∧
    rollNpcKillDrop .npc 20 {} [{ itemId := 100, eligible := true }] [7 / 10] =
      { branch := .npcNonKarma, dropRollHit := false, dropped := [], rngDraws := 1 } ∧
    rollNpcKillDrop .npc 20 {}
      [{ itemId := 201, eligible := true }, { itemId := 202, eligible := true },
       { itemId := 203, eligible := true }, { itemId := 204, eligible := true },
       { itemId := 205, eligible := true }, { itemId := 206, eligible := true },
       { itemId := 207, eligible := true }]
      [1 / 200, 1 / 10, 1 / 10, 1 / 10, 1 / 10, 1 / 10, 1 / 10, 1 / 10] =
      { branch := .npcNonKarma, dropRollHit := true, dropped := [201, 202, 203, 204, 205], rngDraws := 6 } ∧
    rollNpcKillDrop .npc 20 {} [{ itemId := 57, eligible := false }, { itemId := 100, eligible := true }]
      [1 / 200, 1 / 10] = { branch := .npcNonKarma, dropRollHit := true, dropped := [100], rngDraws := 2 } ∧
    rollNpcKillDrop .npc 4 {} [] [] = { branch := .none, dropRollHit := false, dropped := [], rngDraws := 0 } ∧
    rollNpcKillDrop .player 20 {} [] [] =
      { branch := .karma, dropRollHit := false, dropped := [], rngDraws := 0 } ∧
    rollNpcKillDrop .none 20 {} [] [] =
      { branch := .none, dropRollHit := false, dropped := [], rngDraws := 0 } := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩ <;> npc_eval

theorem npcDropAux_length_le (candidates : List NpcDropCandidate) (draws : List Rat)
    (drops : List Nat) (used : Nat) (hp : drops.length ≤ npcDropLimit) :
    (npcDropAux candidates draws drops used).1.length ≤ npcDropLimit := by
  induction candidates generalizing draws drops used with
  | nil => simpa [npcDropAux] using hp
  | cons c rest ih =>
      rw [npcDropAux]
      by_cases hmax : npcDropLimit ≤ drops.length
      · rw [if_pos hmax]; exact hp
      · rw [if_neg hmax]
        have hlt : drops.length < npcDropLimit := by
          unfold npcDropLimit at hmax ⊢; omega
        cases helig : c.eligible with
        | false =>
            rw [if_pos (by simp [helig])]
            exact ih draws drops used hp
        | true =>
            rw [if_neg (by simp [helig])]
            apply ih
            by_cases hhit : decide (draws.headD 0 * 100 < (npcDropItemChancePct c.equipped c.isWeapon : Rat)) = true
            · rw [if_pos hhit]
              rw [List.length_append]
              simp only [List.length_singleton]
              unfold npcDropLimit at hlt ⊢; omega
            · rw [if_neg hhit]
              exact hp

def ineligibleCandidate : NpcDropCandidate := { itemId := 0, eligible := false }

theorem npcDropAux_ineligible_skips (candidates : List NpcDropCandidate) (draws : List Rat)
    (drops : List Nat) (used : Nat) :
    (npcDropAux (ineligibleCandidate :: candidates) draws drops used).1 =
      (npcDropAux candidates draws drops used).1 ∧
    (npcDropAux (ineligibleCandidate :: candidates) draws drops used).2 =
      (npcDropAux candidates draws drops used).2 := by
  cases candidates with
  | nil => simp [npcDropAux, ineligibleCandidate]
  | cons c rest =>
      by_cases hmax : npcDropLimit ≤ drops.length
      · simp [npcDropAux, hmax]
      · have hf : ineligibleCandidate.eligible = false := rfl
        simp [npcDropAux, hmax, hf]

theorem rollNpcKillDrop_dropped_len_le (killer : KillerKind) (level : Nat)
    (guards : NpcDropGuards) (candidates : List NpcDropCandidate) (draws : List Rat) :
    (rollNpcKillDrop killer level guards candidates draws).dropped.length ≤ npcDropLimit := by
  unfold rollNpcKillDrop
  cases deathDropBranch killer level guards with
  | none => simp
  | karma => simp
  | npcNonKarma =>
      dsimp only
      split
      · exact npcDropAux_length_le candidates draws.tail [] 0 (by decide)
      · simp

theorem rollNpcKillDrop_no_branch_empty (killer : KillerKind) (level : Nat)
    (guards : NpcDropGuards) (candidates : List NpcDropCandidate) (draws : List Rat)
    (h : deathDropBranch killer level guards ≠ .npcNonKarma) :
    (rollNpcKillDrop killer level guards candidates draws).dropped = [] ∧
      (rollNpcKillDrop killer level guards candidates draws).rngDraws = 0 := by
  unfold rollNpcKillDrop
  cases hb : deathDropBranch killer level guards with
  | none => simp
  | karma => simp
  | npcNonKarma => exact absurd hb h

-- Group classification theorems (moved from the model module so every public
-- theorem is axiom-audited in `C4Spec/CheckAxioms.lean`).
theorem groupRate_drop_epic (group : DropGroupShape) (profile : RateProfile)
    (he : group.epic = true) :
    groupRate .drop group profile = profile.epicDrop := by
  simp [groupRate, he]

theorem groupRate_drop_epic_adena (profile : RateProfile) :
    groupRate .drop { epic := true, hasAdena := true } profile = profile.epicDrop := by
  simp [groupRate]

theorem groupRate_drop_adena (group : DropGroupShape) (profile : RateProfile)
    (he : group.epic = false) (ha : group.hasAdena = true) :
    groupRate .drop group profile = profile.adena := by
  simp [groupRate, he, ha]

theorem groupRate_drop_plain (group : DropGroupShape) (profile : RateProfile)
    (he : group.epic = false) (ha : group.hasAdena = false) :
    groupRate .drop group profile = profile.drop := by
  simp [groupRate, he, ha]

theorem groupRate_spoil_plain (group : DropGroupShape) (profile : RateProfile)
    (ha : group.hasAdena = false) :
    groupRate .spoil group profile = profile.spoil := by
  simp [groupRate, ha]

theorem groupRate_spoil_adena (group : DropGroupShape) (profile : RateProfile)
    (ha : group.hasAdena = true) :
    groupRate .spoil group profile = profile.adena := by
  simp [groupRate, ha]

theorem groupRate_spoil_epic_ignored (profile : RateProfile) :
    groupRate .spoil { epic := true, hasAdena := false } profile = profile.spoil := by
  simp [groupRate]

end C4Spec.Proofs.Drops
