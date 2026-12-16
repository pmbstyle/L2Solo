import C4Spec.Npc
import C4Spec.Proofs.Rewards

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Npc

open C4Spec.Npc C4Spec.Rewards C4Spec.Proofs.Rewards

/-! Clean-room proofs for the NPC Strong Type max HP rule. Every theorem is
    audited in `C4Spec/CheckAxioms.lean`. -/

theorem effectAdjustedMaxHp_eq (base maxHpMul maxHpAdd : Rat) :
    effectAdjustedMaxHp base maxHpMul maxHpAdd =
      max 1 (roundHalfUpClamped (base * maxHpMul + maxHpAdd)) := rfl

theorem strongTypeMaxHp_eq (base maxHpMul : Rat) :
    strongTypeMaxHp base maxHpMul =
      max 1 (roundHalfUpClamped (base * maxHpMul)) := by
  unfold strongTypeMaxHp effectAdjustedMaxHp
  rw [Rat.add_zero]

theorem effectAdjustedMaxHp_ge_one (base maxHpMul maxHpAdd : Rat) :
    1 ≤ effectAdjustedMaxHp base maxHpMul maxHpAdd := by
  unfold effectAdjustedMaxHp
  exact Nat.le_max_left 1 _

theorem strongTypeMaxHp_ge_one (base maxHpMul : Rat) :
    1 ≤ strongTypeMaxHp base maxHpMul := by
  unfold strongTypeMaxHp
  exact effectAdjustedMaxHp_ge_one base maxHpMul 0

theorem strongTypeMaxHp_natCast (base maxHpMul : Nat) :
    strongTypeMaxHp (base : Rat) (maxHpMul : Rat) = max 1 (base * maxHpMul) := by
  unfold strongTypeMaxHp effectAdjustedMaxHp
  rw [Rat.add_zero, ← Rat.natCast_mul, roundHalfUpClamped_natCast]

theorem strongTypeMaxHp_one_mul (base : Nat) :
    strongTypeMaxHp (base : Rat) 1 = max 1 base := by
  simpa using strongTypeMaxHp_natCast base 1

theorem strongTypeMaxHp_half_eq (base : Nat) :
    strongTypeMaxHpHalf base = max 1 ((base + 1) / 2) := rfl

/-- JavaScript `Math.round` on an exact half: `n * 1/2` rounds half-up to
`(n + 1) / 2` (the tie step). -/
theorem roundHalfUp_half_nat (n : Nat) :
    roundHalfUp ((n : Rat) * (1 / 2)) = (((n + 1) / 2 : Nat) : Int) := by
  have hmod := Nat.mod_two_eq_zero_or_one n
  rcases hmod with h0 | h1
  · have hn : n = 2 * (n / 2) := by omega
    have hq : (2 * (n / 2) + 1) / 2 = n / 2 := by omega
    rw [hn, hq]
    have hx : ((2 * (n / 2) : Nat) : Rat) * (1 / 2) = ((n / 2 : Nat) : Rat) := by
      grind
    rw [hx]
    exact roundHalfUp_intCast _
  · have hn : n = 2 * (n / 2) + 1 := by omega
    have hq : (2 * (n / 2) + 1 + 1) / 2 = n / 2 + 1 := by omega
    rw [hn, hq]
    have hx : ((2 * (n / 2) + 1 : Nat) : Rat) * (1 / 2) =
        ((n / 2 : Nat) : Rat) + 1 / 2 := by
      grind
    rw [hx]
    apply roundHalfUp_eq_of_bounds (n := (((n / 2) + 1 : Nat) : Int))
    · have hc : ((((n / 2) + 1 : Nat) : Int) : Rat) =
          ((n / 2 : Nat) : Rat) + 1 := by
        rw [Rat.intCast_natCast, Rat.natCast_add]
        rfl
      rw [hc]
      grind
    · have hc : ((((n / 2) + 1 : Nat) : Int) : Rat) =
          ((n / 2 : Nat) : Rat) + 1 := by
        rw [Rat.intCast_natCast, Rat.natCast_add]
        rfl
      rw [hc]
      grind

theorem roundHalfUpClamped_half_nat (n : Nat) :
    roundHalfUpClamped ((n : Rat) * (1 / 2)) = (n + 1) / 2 := by
  unfold roundHalfUpClamped
  rw [roundHalfUp_half_nat n]
  have hnn : (0 : Int) ≤ (((n + 1) / 2 : Nat) : Int) := Int.natCast_nonneg _
  rw [Int.max_eq_right hnn]
  exact Int.toNat_natCast _

theorem strongTypeMaxHp_half (base : Nat) :
    strongTypeMaxHp (base : Rat) (1 / 2) = strongTypeMaxHpHalf base := by
  rw [strongTypeMaxHp_eq]
  unfold strongTypeMaxHpHalf
  rw [roundHalfUpClamped_half_nat base]

theorem strongTypeMaxHpHalf_tie_rounds_up (base : Nat) :
    strongTypeMaxHpHalf base = max 1 ((base + 1) / 2) := rfl

theorem strongTypeMaxHp_mono_base {base₁ base₂ maxHpMul : Rat}
    (hmul : 0 ≤ maxHpMul) (hbase : base₁ ≤ base₂) :
    strongTypeMaxHp base₁ maxHpMul ≤ strongTypeMaxHp base₂ maxHpMul := by
  rw [strongTypeMaxHp_eq, strongTypeMaxHp_eq]
  exact Nat.max_le.mpr
    ⟨Nat.le_max_left 1 _,
      Nat.le_trans
        (roundHalfUpClamped_monotone (Rat.mul_le_mul_of_nonneg_right hbase hmul))
        (Nat.le_max_right 1 _)⟩

theorem strongTypeMaxHp_mono_mul {base maxHpMul₁ maxHpMul₂ : Rat}
    (hbase : 0 ≤ base) (hmul : maxHpMul₁ ≤ maxHpMul₂) :
    strongTypeMaxHp base maxHpMul₁ ≤ strongTypeMaxHp base maxHpMul₂ := by
  rw [strongTypeMaxHp_eq, strongTypeMaxHp_eq]
  exact Nat.max_le.mpr
    ⟨Nat.le_max_left 1 _,
      Nat.le_trans
        (roundHalfUpClamped_monotone (Rat.mul_le_mul_of_nonneg_left hmul hbase))
        (Nat.le_max_right 1 _)⟩

theorem strongTypeMaxHp_min_clamp :
    strongTypeMaxHp 1 (1 / 5) = 1 ∧ strongTypeMaxHp 2 (1 / 5) = 1 := by
  constructor
  · rw [strongTypeMaxHp_eq]
    unfold roundHalfUpClamped
    have hr : roundHalfUp ((1 : Rat) * (1 / 5)) = 0 := by
      apply roundHalfUp_eq_of_bounds (n := 0) <;> grind
    rw [hr]
    decide
  · rw [strongTypeMaxHp_eq]
    unfold roundHalfUpClamped
    have hr : roundHalfUp ((2 : Rat) * (1 / 5)) = 0 := by
      apply roundHalfUp_eq_of_bounds (n := 0) <;> grind
    rw [hr]
    decide

theorem strongTypeMaxHp_known_values :
    strongTypeMaxHp 1593 2 = 3186 ∧
      strongTypeMaxHp 1870 2 = 3740 ∧
      strongTypeMaxHp 3054 9 = 27486 ∧
      strongTypeMaxHp 1279 (1 / 2) = 640 ∧
      strongTypeMaxHp 1220 (1 / 2) = 610 ∧
      strongTypeMaxHp 541 (1 / 2) = 271 ∧
      strongTypeMaxHp 62 1 = 62 ∧
      strongTypeMaxHp 1 (1 / 2) = 1 ∧
      strongTypeMaxHp 3 (1 / 2) = 2 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · simpa using strongTypeMaxHp_natCast 1593 2
  · simpa using strongTypeMaxHp_natCast 1870 2
  · simpa using strongTypeMaxHp_natCast 3054 9
  · exact (strongTypeMaxHp_half 1279).trans (by decide)
  · exact (strongTypeMaxHp_half 1220).trans (by decide)
  · exact (strongTypeMaxHp_half 541).trans (by decide)
  · simpa using strongTypeMaxHp_natCast 62 1
  · exact (strongTypeMaxHp_half 1).trans (by decide)
  · exact (strongTypeMaxHp_half 3).trans (by decide)

end C4Spec.Proofs.Npc
