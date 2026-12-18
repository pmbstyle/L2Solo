import C4Spec.Rewards

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Rewards

open C4Spec.Rewards

theorem roundHalfUp_spec (x : Rat) :
    ((roundHalfUp x : Int) : Rat) - 1 / 2 ≤ x ∧
      x < ((roundHalfUp x : Int) : Rat) + 1 / 2 := by
  unfold roundHalfUp
  constructor
  · have h := Rat.floor_le (x + 1 / 2)
    grind
  · have h := Rat.lt_floor_add_one (x + 1 / 2)
    grind

theorem roundHalfUp_eq_of_bounds {x : Rat} {n : Int}
    (h1 : (n : Rat) - 1 / 2 ≤ x) (h2 : x < (n : Rat) + 1 / 2) :
    roundHalfUp x = n := by
  unfold roundHalfUp
  have hge : n ≤ Rat.floor (x + 1 / 2) := by
    rw [Rat.le_floor_iff]
    grind
  have hlt : Rat.floor (x + 1 / 2) < n + 1 := by
    rw [Rat.floor_lt_iff]
    grind
  omega

theorem roundHalfUp_intCast (n : Int) : roundHalfUp (n : Rat) = n := by
  apply roundHalfUp_eq_of_bounds (n := n) <;> grind

theorem roundHalfUp_zero : roundHalfUp (0 : Rat) = 0 := by
  simpa using roundHalfUp_intCast 0

theorem roundHalfUp_mono {x y : Rat} (h : x ≤ y) :
    roundHalfUp x ≤ roundHalfUp y := by
  unfold roundHalfUp
  apply Rat.floor_monotone
  grind

theorem roundHalfUp_nonneg {x : Rat} (h : 0 ≤ x) : 0 ≤ roundHalfUp x := by
  have hs := roundHalfUp_spec x
  by_cases hm : 0 ≤ roundHalfUp x
  · exact hm
  · have hlt : roundHalfUp x < 0 := by omega
    have hstep : roundHalfUp x + 1 ≤ 0 := by omega
    have hcast : ((roundHalfUp x + 1 : Int) : Rat) ≤ 0 := by
      have hc := Rat.intCast_le_intCast.mpr hstep
      simpa using hc
    have hlt0 : x < 0 := by grind
    exact False.elim ((Rat.not_lt.mpr h) hlt0)

theorem roundHalfUpClamped_cast_of_nonneg {x : Rat} (h : 0 ≤ x) :
    ((roundHalfUpClamped x : Nat) : Rat) = ((roundHalfUp x : Int) : Rat) := by
  unfold roundHalfUpClamped
  have hnn : 0 ≤ roundHalfUp x := roundHalfUp_nonneg h
  have hmax : max 0 (roundHalfUp x) = roundHalfUp x := by
    simp [Int.max_def, hnn]
  rw [hmax]
  have hcastInt : ((roundHalfUp x).toNat : Int) = roundHalfUp x :=
    Int.toNat_of_nonneg hnn
  have h1 : (((roundHalfUp x).toNat : Int) : Rat) = ((roundHalfUp x : Int) : Rat) := by
    rw [hcastInt]
  have h2 : (((roundHalfUp x).toNat : Int) : Rat) =
      (((roundHalfUp x).toNat : Nat) : Rat) :=
    Rat.intCast_natCast (roundHalfUp x).toNat
  exact h2.symm.trans h1

theorem roundHalfUpClamped_spec_of_nonneg {x : Rat} (h : 0 ≤ x) :
    ((roundHalfUpClamped x : Nat) : Rat) - 1 / 2 ≤ x ∧
      x < ((roundHalfUpClamped x : Nat) : Rat) + 1 / 2 := by
  have hc := roundHalfUpClamped_cast_of_nonneg h
  have hs := roundHalfUp_spec x
  constructor
  · rw [hc]; exact hs.1
  · rw [hc]; exact hs.2

theorem roundHalfUpClamped_zero : roundHalfUpClamped (0 : Rat) = 0 := by
  have hzero : roundHalfUp (0 : Rat) = 0 := roundHalfUp_zero
  simp [roundHalfUpClamped, hzero]

theorem roundHalfUpClamped_natCast (n : Nat) :
    roundHalfUpClamped (n : Rat) = n := by
  unfold roundHalfUpClamped
  have hr : roundHalfUp (n : Rat) = (n : Int) := by
    have hcast : ((n : Int) : Rat) = (n : Rat) := Rat.intCast_natCast n
    rw [← hcast]
    exact roundHalfUp_intCast (n : Int)
  rw [hr]
  simp [Int.max_def]

theorem roundHalfUpClamped_monotone {x y : Rat} (h : x ≤ y) :
    roundHalfUpClamped x ≤ roundHalfUpClamped y := by
  unfold roundHalfUpClamped
  have hm : roundHalfUp x ≤ roundHalfUp y := roundHalfUp_mono h
  by_cases hx : 0 ≤ roundHalfUp x
  · have hy : 0 ≤ roundHalfUp y := by omega
    have hmaxx : max 0 (roundHalfUp x) = roundHalfUp x := by
      simp [Int.max_def, hx]
    have hmaxy : max 0 (roundHalfUp y) = roundHalfUp y := by
      simp [Int.max_def, hy]
    rw [hmaxx, hmaxy]
    have h1 := Int.toNat_of_nonneg hx
    have h2 := Int.toNat_of_nonneg hy
    omega
  · have hx' : roundHalfUp x < 0 := by omega
    have hmaxx : max 0 (roundHalfUp x) = 0 := by
      simp [Int.max_def, hx]
    rw [hmaxx]
    exact Nat.zero_le _

theorem roundHalfUpClamped_nonpos {x : Rat} (h : x ≤ 0) :
    roundHalfUpClamped x = 0 := by
  have hs := roundHalfUp_spec x
  have hrle : roundHalfUp x ≤ 0 := by
    by_cases hm : roundHalfUp x ≤ 0
    · exact hm
    · have hm1 : 1 ≤ roundHalfUp x := by omega
      have hcast : ((1 : Int) : Rat) ≤ ((roundHalfUp x : Int) : Rat) := by
        exact Rat.intCast_le_intCast.mpr hm1
      have hhalf : (1 / 2 : Rat) ≤ x := by grind
      have hpos : (0 : Rat) < 1 / 2 := by grind
      grind
  unfold roundHalfUpClamped
  have hmm : max 0 (roundHalfUp x) = 0 := by
    by_cases hm : 0 ≤ roundHalfUp x
    · have hm0 : roundHalfUp x = 0 := by omega
      simp [Int.max_def, hm, hm0]
    · simp [Int.max_def, hm]
  rw [hmm]
  simp

theorem calcAcquiredExpRat_nonneg (level : Nat) {coefficient : Rat}
    (hc : 0 ≤ coefficient) : 0 ≤ calcAcquiredExpRat level coefficient := by
  unfold calcAcquiredExpRat
  apply Rat.mul_nonneg
  · exact Rat.natCast_nonneg
  · exact hc

theorem calcAcquiredExpRat_zero_level (coefficient : Rat) :
    calcAcquiredExpRat 0 coefficient = 0 := by
  unfold calcAcquiredExpRat
  simp

theorem calcAcquiredExpRat_mono_level {level₁ level₂ : Nat} {coefficient : Rat}
    (hl : level₁ ≤ level₂) (hc : 0 ≤ coefficient) :
    calcAcquiredExpRat level₁ coefficient ≤ calcAcquiredExpRat level₂ coefficient := by
  unfold calcAcquiredExpRat
  apply Rat.mul_le_mul_of_nonneg_right _ hc
  have hsq : level₁ * level₁ ≤ level₂ * level₂ := Nat.mul_le_mul hl hl
  exact Rat.natCast_le_natCast.mpr hsq

theorem calcAcquiredExpRat_natCast (level coefficient : Nat) :
    calcAcquiredExpRat level (coefficient : Rat) =
      (calcAcquiredExpNat level coefficient : Rat) := by
  unfold calcAcquiredExpRat calcAcquiredExpNat
  rw [← Rat.natCast_mul (level * level) coefficient]

theorem five_sixth_nonneg : (0 : Rat) ≤ 5 / 6 := by grind

theorem five_sixth_le_one : (5 / 6 : Rat) ≤ 1 := by grind

theorem five_sixth_pow_step (n : Nat) :
    (5 / 6 : Rat) ^ (n + 1) ≤ (5 / 6 : Rat) ^ n := by
  rw [Rat.pow_succ]
  have hpow : 0 ≤ (5 / 6 : Rat) ^ n := Rat.pow_nonneg five_sixth_nonneg
  have h := Rat.mul_le_mul_of_nonneg_left five_sixth_le_one hpow
  simpa using h

theorem five_sixth_pow_add_le (a d : Nat) :
    (5 / 6 : Rat) ^ (a + d) ≤ (5 / 6 : Rat) ^ a := by
  induction d with
  | zero => simp
  | succ d ih =>
      have hstep : (5 / 6 : Rat) ^ (a + d + 1) ≤ (5 / 6 : Rat) ^ (a + d) := by
        simpa [Nat.add_assoc] using five_sixth_pow_step (a + d)
      exact Rat.le_trans hstep ih

theorem five_sixth_pow_antitone {a b : Nat} (h : a ≤ b) :
    (5 / 6 : Rat) ^ b ≤ (5 / 6 : Rat) ^ a := by
  have hb : b = a + (b - a) := by omega
  rw [hb]
  exact five_sixth_pow_add_le a (b - a)

theorem five_sixth_pow_le_one (n : Nat) : (5 / 6 : Rat) ^ n ≤ 1 := by
  have h := five_sixth_pow_antitone (a := 0) (b := n) (Nat.zero_le n)
  simpa using h

theorem gapFactor_of_le (killer target : Nat) (h : killer ≤ target + 5) :
    gapFactor killer target = 1 := by
  unfold gapFactor
  rw [if_pos h]

theorem gapFactor_of_gt (killer target : Nat) (h : target + 5 < killer) :
    gapFactor killer target = (5 / 6 : Rat) ^ (killer - target - 5) := by
  unfold gapFactor
  have hnot : ¬ killer ≤ target + 5 := by omega
  rw [if_neg hnot]

theorem gapFactor_pos (killer target : Nat) : 0 < gapFactor killer target := by
  unfold gapFactor
  by_cases h : killer ≤ target + 5
  · rw [if_pos h]; grind
  · rw [if_neg h]
    apply Rat.pow_pos
    grind

theorem gapFactor_nonneg (killer target : Nat) : 0 ≤ gapFactor killer target := by
  have h := gapFactor_pos killer target
  grind

theorem gapFactor_le_one (killer target : Nat) : gapFactor killer target ≤ 1 := by
  unfold gapFactor
  by_cases h : killer ≤ target + 5
  · rw [if_pos h]
    exact Rat.le_refl
  · rw [if_neg h]
    exact five_sixth_pow_le_one (killer - target - 5)

theorem gapFactor_antitone_killer {target k₁ k₂ : Nat} (h : k₁ ≤ k₂) :
    gapFactor k₂ target ≤ gapFactor k₁ target := by
  unfold gapFactor
  by_cases h1 : k₁ ≤ target + 5
  · by_cases h2 : k₂ ≤ target + 5
    · rw [if_pos h1, if_pos h2]
      exact Rat.le_refl
    · rw [if_pos h1, if_neg h2]
      exact five_sixth_pow_le_one (k₂ - target - 5)
  · have hk1 : ¬ k₁ ≤ target + 5 := by omega
    have hk2 : ¬ k₂ ≤ target + 5 := by omega
    rw [if_neg hk2, if_neg hk1]
    apply five_sixth_pow_antitone
    omega

theorem overhitRatio_le_quarter (d m : Rat) : overhitRatio d m ≤ 1 / 4 := by
  unfold overhitRatio
  by_cases h : d / m ≤ 1 / 4
  · rw [if_pos h]
    exact h
  · rw [if_neg h]
    exact Rat.le_refl

theorem overhitRatio_le_damage_ratio (d m : Rat) :
    overhitRatio d m ≤ d / m := by
  unfold overhitRatio
  by_cases h : d / m ≤ 1 / 4
  · rw [if_pos h]
    exact Rat.le_refl
  · rw [if_neg h]
    apply Rat.le_of_lt
    exact Rat.not_le.mp h

theorem overhitRatio_eq_quarter_of_ge {d m : Rat} (hge : 1 / 4 ≤ d / m) :
    overhitRatio d m = 1 / 4 := by
  unfold overhitRatio
  by_cases h : d / m ≤ 1 / 4
  · rw [if_pos h]
    exact Rat.le_antisymm h hge
  · rw [if_neg h]

theorem overhitRatio_nonneg {d m : Rat} (hd : 0 ≤ d) (hm : 0 < m) :
    0 ≤ overhitRatio d m := by
  unfold overhitRatio
  by_cases h : d / m ≤ 1 / 4
  · rw [if_pos h]
    rw [Rat.div_def]
    apply Rat.mul_nonneg hd
    exact Rat.le_of_lt (Rat.inv_pos.mpr hm)
  · rw [if_neg h]
    grind

theorem overhitRatio_zero_of_zero_damage {m : Rat} (hm : 0 < m) :
    overhitRatio 0 m = 0 := by
  have h0 : (0 : Rat) / m = 0 := by
    rw [Rat.div_def]
    simp
  have hle : (0 : Rat) / m ≤ 1 / 4 := by rw [h0]; grind
  unfold overhitRatio
  rw [if_pos hle]
  exact h0

theorem truncFloor_cast_eq {x : Rat} (hx : 0 ≤ x) :
    ((truncFloor x : Nat) : Rat) = ((Rat.floor x : Int) : Rat) := by
  unfold truncFloor
  have hnn : 0 ≤ Rat.floor x := (Rat.le_floor_iff).mpr (by simpa using hx)
  have h1 : ((Int.toNat (Rat.floor x) : Int) : Rat) = ((Rat.floor x : Int) : Rat) := by
    rw [Int.toNat_of_nonneg hnn]
  have h2 : ((Int.toNat (Rat.floor x) : Nat) : Rat) =
      ((Int.toNat (Rat.floor x) : Int) : Rat) := Rat.intCast_natCast _
  rw [h2, h1]

theorem truncFloor_le_of_nonneg {x : Rat} (hx : 0 ≤ x) :
    ((truncFloor x : Nat) : Rat) ≤ x := by
  rw [truncFloor_cast_eq hx]
  exact Rat.floor_le x

theorem truncFloor_add_one_gt (x : Rat) : x < ((truncFloor x : Nat) : Rat) + 1 := by
  by_cases hx : 0 ≤ x
  · rw [truncFloor_cast_eq hx]
    have h := Rat.lt_floor_add_one x
    have hcast : ((Rat.floor x + 1 : Int) : Rat) = ((Rat.floor x : Int) : Rat) + 1 := by
      push_cast; rfl
    rw [hcast] at h
    exact h
  · have hnn : 0 ≤ ((truncFloor x : Nat) : Rat) := Rat.natCast_nonneg
    have hx' : x ≤ 0 := by grind
    grind

theorem truncFloor_of_bounds {x : Rat} {n : Nat} (h1 : (n : Rat) ≤ x)
    (h2 : x < (n : Rat) + 1) : truncFloor x = n := by
  unfold truncFloor
  have hl : (n : Int) ≤ x.floor := (Rat.le_floor_iff).mpr h1
  have hu : x.floor < (n : Int) + 1 := by
    rw [Rat.floor_lt_iff]
    push_cast
    exact h2
  have heq : x.floor = (n : Int) := by omega
  rw [heq]
  rfl

theorem overhitBonus_spec {base d m : Rat} (hb : 0 ≤ base) (hd : 0 ≤ d)
    (hm : 0 < m) :
    overhitBonus base d m ≤ base * overhitRatio d m ∧
      base * overhitRatio d m < overhitBonus base d m + 1 ∧
      0 ≤ overhitBonus base d m := by
  have hr : 0 ≤ overhitRatio d m := overhitRatio_nonneg hd hm
  have hx : 0 ≤ base * overhitRatio d m := Rat.mul_nonneg hb hr
  have hle := truncFloor_le_of_nonneg hx
  have hgt := truncFloor_add_one_gt (base * overhitRatio d m)
  unfold overhitBonus
  refine ⟨hle, hgt, Rat.natCast_nonneg⟩

theorem overhitHalfTie_truncates :
    overhitBonus 29 25 200 = 3 ∧ adjustedExp 29 25 200 = 32 := by
  have hratio : overhitRatio 25 200 = 1 / 8 := by
    unfold overhitRatio
    have h : (25 : Rat) / 200 ≤ 1 / 4 := by grind
    rw [if_pos h]
    grind
  have hx : (29 : Rat) * overhitRatio 25 200 = 29 / 8 := by rw [hratio]; grind
  have htrunc : truncFloor ((29 : Rat) * overhitRatio 25 200) = 3 := by
    apply truncFloor_of_bounds
    · rw [hx]; grind
    · rw [hx]; grind
  constructor
  · unfold overhitBonus; rw [htrunc]; grind
  · unfold adjustedExp overhitBonus; rw [htrunc]; grind

theorem overhitBonus_nonneg {base d m : Rat} (hb : 0 ≤ base) (hd : 0 ≤ d)
    (hm : 0 < m) : 0 ≤ overhitBonus base d m :=
  (overhitBonus_spec hb hd hm).2.2

theorem adjustedExp_ge_base {base d m : Rat} (hb : 0 ≤ base) (hd : 0 ≤ d)
    (hm : 0 < m) : base ≤ adjustedExp base d m := by
  have hb0 : 0 ≤ overhitBonus base d m := overhitBonus_nonneg hb hd hm
  unfold adjustedExp
  grind

theorem adjustedExp_bounds {base d m : Rat} (hb : 0 ≤ base) (hd : 0 ≤ d)
    (hm : 0 < m) :
    base ≤ adjustedExp base d m ∧
      adjustedExp base d m ≤ base + base * overhitRatio d m ∧
      adjustedExp base d m < base + base * (1 / 4) + 1 := by
  have h1 := (overhitBonus_spec hb hd hm).1
  have h2 := (overhitBonus_spec hb hd hm).2.1
  have hr := overhitRatio_le_quarter d m
  have hmul : base * overhitRatio d m ≤ base * (1 / 4) :=
    Rat.mul_le_mul_of_nonneg_left hr hb
  have hb0 : 0 ≤ overhitBonus base d m := (overhitBonus_spec hb hd hm).2.2
  unfold adjustedExp
  refine ⟨?_, ?_, ?_⟩
  · grind
  · grind
  · grind

theorem soloPipelineFromShare_zero_share (r mul : Rat) :
    soloPipelineFromShare 0 r mul = 0 := by
  unfold soloPipelineFromShare
  have h0 : ((0 : Nat) : Rat) * r * mul = 0 := by grind
  rw [h0]
  exact roundHalfUpClamped_zero

theorem soloPipelineFromShare_zero_rate (share : Nat) (mul : Rat) :
    soloPipelineFromShare share 0 mul = 0 := by
  unfold soloPipelineFromShare
  have h0 : ((share : Nat) : Rat) * 0 * mul = 0 := by grind
  rw [h0]
  exact roundHalfUpClamped_zero

theorem soloPipelineFromShare_zero_mul (share : Nat) (r : Rat) :
    soloPipelineFromShare share r 0 = 0 := by
  unfold soloPipelineFromShare
  have h0 : ((share : Nat) : Rat) * r * 0 = 0 := by grind
  rw [h0]
  exact roundHalfUpClamped_zero

theorem soloPipelineFromShare_one_one (share : Nat) :
    soloPipelineFromShare share 1 1 = share := by
  unfold soloPipelineFromShare
  have heq : ((share : Nat) : Rat) * 1 * 1 = (share : Rat) := by grind
  rw [heq]
  exact roundHalfUpClamped_natCast share

theorem soloPipelineFromShare_mono_rate {share : Nat} {r₁ r₂ mul : Rat}
    (hr : r₁ ≤ r₂) (hmul : 0 ≤ mul) :
    soloPipelineFromShare share r₁ mul ≤ soloPipelineFromShare share r₂ mul := by
  unfold soloPipelineFromShare
  apply roundHalfUpClamped_monotone
  have hshare : 0 ≤ ((share : Nat) : Rat) := Rat.natCast_nonneg
  have h1 : ((share : Nat) : Rat) * r₁ ≤ ((share : Nat) : Rat) * r₂ :=
    Rat.mul_le_mul_of_nonneg_left hr hshare
  exact Rat.mul_le_mul_of_nonneg_right h1 hmul

theorem soloPipelineFromShare_mono_mul {share : Nat} {r mul₁ mul₂ : Rat}
    (hmul : mul₁ ≤ mul₂) (hr : 0 ≤ r) :
    soloPipelineFromShare share r mul₁ ≤ soloPipelineFromShare share r mul₂ := by
  unfold soloPipelineFromShare
  apply roundHalfUpClamped_monotone
  have hshare : 0 ≤ ((share : Nat) : Rat) := Rat.natCast_nonneg
  have hnonneg : 0 ≤ ((share : Nat) : Rat) * r := Rat.mul_nonneg hshare hr
  exact Rat.mul_le_mul_of_nonneg_left hmul hnonneg

theorem soloPipelineExp_nonneg (adjusted expRate expMul : Rat) :
    0 ≤ soloPipelineExp adjusted expRate expMul :=
  Nat.zero_le _

theorem soloPipelineExp_mono_rate (adjusted : Rat) {r₁ r₂ mul : Rat}
    (hr : r₁ ≤ r₂) (hmul : 0 ≤ mul) :
    soloPipelineExp adjusted r₁ mul ≤ soloPipelineExp adjusted r₂ mul := by
  unfold soloPipelineExp
  exact soloPipelineFromShare_mono_rate hr hmul

theorem soloPipelineExp_mono_mul (adjusted : Rat) {r mul₁ mul₂ : Rat}
    (hmul : mul₁ ≤ mul₂) (hr : 0 ≤ r) :
    soloPipelineExp adjusted r mul₁ ≤ soloPipelineExp adjusted r mul₂ := by
  unfold soloPipelineExp
  exact soloPipelineFromShare_mono_mul hmul hr

theorem soloPipeline_order_matters :
    soloPipelineExp (1 / 3) 6 1 = 0 ∧
      rateThenRoundExp (1 / 3) 6 1 = 2 := by
  constructor
  · unfold soloPipelineExp soloPipelineFromShare
    have hround : roundHalfUpClamped (1 / 3 : Rat) = 0 := by
      unfold roundHalfUpClamped
      have hspec : roundHalfUp (1 / 3 : Rat) = 0 := by
        apply roundHalfUp_eq_of_bounds (n := 0) <;> grind
      rw [hspec]
      simp [Int.max_def]
    rw [hround]
    have h0 : ((0 : Nat) : Rat) * 6 * 1 = 0 := by grind
    rw [h0]
    exact roundHalfUpClamped_zero
  · unfold rateThenRoundExp
    have hval : (1 / 3 : Rat) * 6 * 1 = 2 := by grind
    rw [hval]
    have h2 : roundHalfUpClamped (2 : Rat) = 2 := by
      simpa using roundHalfUpClamped_natCast 2
    rw [h2]

-- Strong Type reward and kill-pipeline composition (audit M5 evidence fixes)
theorem strongTypeMul_known_values :
    strongTypeMul 4303 = 2 ∧ strongTypeMul 4304 = 3 ∧ strongTypeMul 4305 = 4 ∧
    strongTypeMul 4306 = 5 ∧ strongTypeMul 4307 = 6 ∧ strongTypeMul 4310 = 9 ∧
    strongTypeMul 4311 = 1 / 2 ∧ strongTypeMul 0 = 1 := by
  simp [strongTypeMul]

theorem strongTypeMul_pos (id : Nat) : 0 < strongTypeMul id := by
  unfold strongTypeMul; split <;> grind

theorem strongTypeMul_le_nine (id : Nat) : strongTypeMul id ≤ 9 := by
  unfold strongTypeMul; split <;> grind

theorem strongTypeRewardExp_eq (level coeff : Nat) (mul : Rat) :
    strongTypeRewardExp level coeff mul = calcAcquiredExpRat level (coeff : Rat) * mul := rfl

theorem strongTypeRewardExp_nonneg (level coeff : Nat) {mul : Rat} (hm : 0 ≤ mul) :
    0 ≤ strongTypeRewardExp level coeff mul := by
  unfold strongTypeRewardExp
  exact Rat.mul_nonneg (calcAcquiredExpRat_nonneg level Rat.natCast_nonneg) hm

theorem strongTypeRewardSp_eq (sp : Nat) (mul : Rat) :
    strongTypeRewardSp sp mul = (sp : Rat) * mul := rfl

theorem strongTypeRewardSp_nonneg (sp : Nat) {mul : Rat} (hm : 0 ≤ mul) :
    0 ≤ strongTypeRewardSp sp mul := by
  unfold strongTypeRewardSp
  exact Rat.mul_nonneg Rat.natCast_nonneg hm

theorem strongTypeReward_known_values :
    strongTypeRewardExp 40 10 9 = 144000 ∧ strongTypeRewardExp 40 10 2 = 32000 ∧
    strongTypeRewardSp 100 9 = 900 := by
  unfold strongTypeRewardExp strongTypeRewardSp calcAcquiredExpRat; grind

theorem killPipelineExp_eq (gapAdjustedExp bonusRatio expRate expMul : Rat) :
    killPipelineExp gapAdjustedExp bonusRatio expRate expMul =
      soloPipelineFromShare
        (roundHalfUpClamped (applyOverhitRatio gapAdjustedExp bonusRatio)) expRate expMul := rfl

theorem killPipelineExp_zero_rate (gapAdjustedExp bonusRatio expMul : Rat) :
    killPipelineExp gapAdjustedExp bonusRatio 0 expMul = 0 := by
  unfold killPipelineExp soloPipelineExp
  exact soloPipelineFromShare_zero_rate _ _

theorem killPipelineExp_zero_mul (gapAdjustedExp bonusRatio expRate : Rat) :
    killPipelineExp gapAdjustedExp bonusRatio expRate 0 = 0 := by
  unfold killPipelineExp soloPipelineExp
  exact soloPipelineFromShare_zero_mul _ _

end C4Spec.Proofs.Rewards
