import C4Spec.Reflection

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Reflection

open C4Spec.Reflection
open C4Spec.Rewards

/-! Clean-room proofs for the effect reflection split, bow guard, skill roll
boundary and redirect gates. -/

theorem meleeReflected_le_max (damage maxHp pct : Nat) :
    meleeReflected damage maxHp pct ≤ maxHp := by
  unfold meleeReflected; exact Nat.min_le_left _ _

theorem meleeReflected_le_damage (damage maxHp pct : Nat) (hpct : pct ≤ 100) :
    meleeReflected damage maxHp pct ≤ damage := by
  unfold meleeReflected
  apply Nat.le_trans (Nat.min_le_right maxHp (damage * pct / 100))
  have h1 : damage * pct ≤ damage * 100 := Nat.mul_le_mul_left damage hpct
  have h2 : damage * pct / 100 ≤ damage * 100 / 100 := Nat.div_le_div_right h1
  simpa using h2

theorem melee_split_conservation (damage maxHp pct : Nat) (hpct : pct ≤ 100) :
    meleeKept damage maxHp pct + meleeReflected damage maxHp pct = damage := by
  unfold meleeKept
  have h := meleeReflected_le_damage damage maxHp pct hpct
  omega

theorem meleeBow_no_reflect (damage maxHp pct : Nat) :
    bowReflected true damage maxHp pct = 0 := by
  unfold bowReflected; simp

theorem melee_nonbow_reflects (damage maxHp pct : Nat) :
    bowReflected false damage maxHp pct = meleeReflected damage maxHp pct := by
  unfold bowReflected; simp

theorem melee_known :
    meleeReflected 200 1000 5 = 10 ∧ meleeKept 200 1000 5 = 190 ∧
      meleeReflected 200 1000 9 = 18 ∧ meleeKept 200 1000 9 = 182 ∧
      meleeReflected 2000 500 100 = 500 ∧ meleeKept 2000 500 100 = 1500 ∧
      bowReflected true 200 1000 9 = 0 := by
  decide

theorem reflectsSkill_iff (stat roll : Rat) :
    reflectsSkill stat roll = true ↔ roll * 100 < stat := by
  unfold reflectsSkill
  exact decide_eq_true_iff

theorem reflectsSkill_boundary :
    reflectsSkill 10 0.05 = true ∧ reflectsSkill 10 0.15 = false ∧
      reflectsSkill 10 0.0999 = true ∧ reflectsSkill 10 0.1 = false ∧
      reflectsSkill 0 0 = false := by
  constructor
  · rw [reflectsSkill_iff]; grind
  constructor
  · cases h : reflectsSkill 10 0.15 with
    | false => rfl
    | true => rw [reflectsSkill_iff] at h; grind
  constructor
  · rw [reflectsSkill_iff]; grind
  constructor
  · cases h : reflectsSkill 10 0.1 with
    | false => rfl
    | true => rw [reflectsSkill_iff] at h; grind
  · cases h : reflectsSkill 0 0 with
    | false => rfl
    | true => rw [reflectsSkill_iff] at h; grind

theorem reflectsSkill_nonpos (stat roll : Rat) (hstat : stat ≤ 0) (hroll : 0 ≤ roll) :
    reflectsSkill stat roll = false := by
  cases h : reflectsSkill stat roll with
  | false => rfl
  | true =>
      rw [reflectsSkill_iff] at h
      have : 0 ≤ roll * 100 := Rat.mul_nonneg hroll (by decide)
      grind

theorem redirect_raid_boss_excluded (lands reflectRoll selfTarget : Bool) :
    redirectsToCaster lands reflectRoll true selfTarget = false := by
  unfold redirectsToCaster; simp

theorem redirect_self_excluded (lands reflectRoll isRaidBoss : Bool) :
    redirectsToCaster lands reflectRoll isRaidBoss true = false := by
  unfold redirectsToCaster; simp

theorem redirect_iff (lands reflectRoll isRaidBoss selfTarget : Bool) :
    redirectsToCaster lands reflectRoll isRaidBoss selfTarget = true ↔
      lands = true ∧ reflectRoll = true ∧ isRaidBoss = false ∧ selfTarget = false := by
  unfold redirectsToCaster
  constructor
  · intro h
    simp only [Bool.and_eq_true_iff] at h
    rcases h with ⟨⟨⟨hl, hr⟩, hb⟩, hs⟩
    refine ⟨hl, hr, ?_, ?_⟩
    · cases isRaidBoss <;> simp_all
    · cases selfTarget <;> simp_all
  · rintro ⟨hl, hr, hb, hs⟩
    simp [hl, hr, hb, hs]

end C4Spec.Proofs.Reflection
