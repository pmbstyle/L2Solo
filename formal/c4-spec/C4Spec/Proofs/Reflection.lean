import C4Spec.Reflection

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Reflection

open C4Spec.Reflection
open C4Spec.Rewards
open C4Spec.Rounding

/-! Clean-room proofs for the reference melee reflection split (redirect first,
    then cap the reflected share at maxHp), bow/zero guards, skill roll boundary
    and redirect gates. -/

theorem meleeRedirected_le_damage (damage pct : Nat) (bow : Bool) :
    meleeRedirected damage pct bow ≤ damage := by
  unfold meleeRedirected
  by_cases hb : bow = true
  · simp [hb]
  · by_cases hp : pct = 0
    · simp [hb, hp]
    · by_cases hd : damage = 0
      · simp [hb, hp, hd]
      · simp [hb, hp, hd]
        exact Nat.min_le_left _ _

theorem meleeRedirected_floor (damage pct : Nat) (bow : Bool) :
    meleeRedirected damage pct bow =
      if bow || pct = 0 || damage = 0 then 0 else min damage (damage * pct / 100) := rfl

theorem meleeReflected_le_max (damage pct maxHp : Nat) (bow : Bool) :
    meleeReflected damage pct maxHp bow ≤ maxHp := by
  unfold meleeReflected; exact Nat.min_le_right _ _

theorem meleeReflected_le_redirected (damage pct maxHp : Nat) (bow : Bool) :
    meleeReflected damage pct maxHp bow ≤ meleeRedirected damage pct bow := by
  unfold meleeReflected; exact Nat.min_le_left _ _

theorem melee_split_conservation (damage pct : Nat) (bow : Bool) :
    meleeKept damage pct bow = damage ∧ meleeRedirected damage pct bow ≤ damage :=
  ⟨rfl, meleeRedirected_le_damage damage pct bow⟩

theorem melee_kept_add_reflected_le (damage pct maxHp : Nat) (bow : Bool) :
    meleeKept damage pct bow + meleeReflected damage pct maxHp bow ≤ damage + min damage maxHp := by
  unfold meleeKept
  have hred := meleeRedirected_le_damage damage pct bow
  have hle := meleeReflected_le_redirected damage pct maxHp bow
  have hmax := meleeReflected_le_max damage pct maxHp bow
  omega

theorem meleeBow_no_reflect (damage maxHp pct : Nat) :
    bowReflected true damage maxHp pct = 0 := by
  unfold bowReflected meleeReflected meleeRedirected; simp

theorem melee_zero_pct_no_reflect (damage maxHp : Nat) (bow : Bool) :
    meleeReflected damage 0 maxHp bow = 0 := by
  unfold meleeReflected meleeRedirected; simp

theorem melee_zero_damage_no_reflect (pct maxHp : Nat) (bow : Bool) :
    meleeReflected 0 pct maxHp bow = 0 := by
  unfold meleeReflected meleeRedirected; simp

theorem melee_known :
    meleeRedirected 200 5 false = 10 ∧ meleeReflected 200 5 1000 false = 10 ∧
      meleeKept 200 5 false = 200 ∧
      meleeRedirected 200 9 false = 18 ∧ meleeReflected 200 9 1000 false = 18 ∧
      meleeKept 200 9 false = 200 ∧
      meleeRedirected 2000 100 false = 2000 ∧ meleeReflected 2000 100 500 false = 500 ∧
      meleeKept 2000 100 false = 2000 ∧
      meleeRedirected 200 9 true = 0 ∧ meleeReflected 200 9 1000 true = 0 := by
  decide

theorem melee_cap_known :
    meleeReflected 2000 100 500 false = 500 ∧
      meleeKept 2000 100 false + meleeReflected 2000 100 500 false = 2500 ∧
      meleeKept 2000 100 false = 2000 := by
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
