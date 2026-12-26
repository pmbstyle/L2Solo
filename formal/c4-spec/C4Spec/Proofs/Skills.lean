import C4Spec.Skills
import C4Spec.Proofs.Effects

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Skills

open C4Spec.Skills
open C4Spec.Effects
open C4Spec.Proofs.Effects
open C4Spec.Rounding
open C4Spec.Rewards

/-! Clean-room proofs for the D3b skill restoration, cast-timeline, cleanse,
toggle and hot rules. Runtime f64 parity and RNG streams are pinned by oracle
vectors; the exact rational/integer models and known values are proved here. -/

theorem jsRound_eq_of_bounds {x : Rat} {n : Int}
    (h1 : (n : Rat) - 1 / 2 ≤ x) (h2 : x < (n : Rat) + 1 / 2) : jsRound x = n := by
  unfold jsRound
  have hge : n ≤ Rat.floor (x + 1 / 2) := by rw [Rat.le_floor_iff]; grind
  have hlt : Rat.floor (x + 1 / 2) < n + 1 := by rw [Rat.floor_lt_iff]; grind
  omega

theorem jsFloor_eq_of_bounds {x : Rat} {n : Int}
    (h1 : (n : Rat) ≤ x) (h2 : x < (n : Rat) + 1) : jsFloor x = n := by
  unfold jsFloor
  have h1' : n ≤ Rat.floor x := (Rat.le_floor_iff).mpr (by simpa using h1)
  have h2' : Rat.floor x < n + 1 := (Rat.floor_lt_iff).mpr (by simpa using h2)
  omega

/-! ### Healing -/

theorem healShotMul_known :
    healShotMul false false = 1 ∧ healShotMul true false = 13 / 10 ∧
      healShotMul true true = 3 / 2 ∧ healShotMul false true = 3 / 2 := by
  unfold healShotMul; grind

theorem shotBoostsHeal_known :
    shotBoostsHeal "heal" = true ∧ shotBoostsHeal "healHot" = true ∧
      shotBoostsHeal "healCleanse" = true ∧ shotBoostsHeal "healPercent" = false ∧
      shotBoostsHeal "healStatic" = false ∧ shotBoostsHeal "damage" = false := by
  decide

theorem healAmount_plain : healAmount 100 1 1 true = 100 := by
  unfold healAmount; dsimp only
  rw [jsRound_eq_of_bounds (n := 100) (by grind) (by grind)]; simp

theorem healAmount_spiritshot : healAmount 100 (healShotMul true false) 1 true = 130 := by
  unfold healAmount healShotMul; dsimp only
  rw [jsRound_eq_of_bounds (n := 130) (by grind) (by grind)]; simp

theorem healAmount_blessed : healAmount 100 (healShotMul false true) 1 true = 150 := by
  unfold healAmount healShotMul; dsimp only
  rw [jsRound_eq_of_bounds (n := 150) (by grind) (by grind)]; simp

theorem healAmount_blessed_and_spiritshot :
    healAmount 100 (healShotMul true true) 1 true = 150 := by
  unfold healAmount healShotMul; dsimp only
  rw [jsRound_eq_of_bounds (n := 150) (by grind) (by grind)]; simp

theorem healAmount_zero_power : healAmount 0 1 1 true = 0 := by
  unfold healAmount; dsimp only
  rw [jsRound_eq_of_bounds (n := 0) (by grind) (by grind)]; simp

theorem healAmount_negative_power : healAmount (-5) 1 1 true = 0 := by
  unfold healAmount; dsimp only
  rw [jsRound_eq_of_bounds (n := 0) (by grind) (by grind)]; simp

theorem healAmount_gainHp : healAmount 100 1 1.2 true = 120 := by
  unfold healAmount; dsimp only
  rw [jsRound_eq_of_bounds (n := 120) (by grind) (by grind)]; simp

theorem healAmount_tie_round : healAmount 100.5 1 1 false = 101 := by
  unfold healAmount; dsimp only
  rw [jsRound_eq_of_bounds (n := 101) (by grind) (by grind)]; simp

theorem healPercent_known :
    healPercentAmount 1000 10 = 100 ∧ healPercentAmount 1001 33 = 330 ∧
      healPercentAmount 100 2.5 = 3 := by
  refine ⟨?_, ?_, ?_⟩
  · unfold healPercentAmount; rw [jsRound_eq_of_bounds (n := 100) (by grind) (by grind)]; simp
  · unfold healPercentAmount; rw [jsRound_eq_of_bounds (n := 330) (by grind) (by grind)]; simp
  · unfold healPercentAmount; rw [jsRound_eq_of_bounds (n := 3) (by grind) (by grind)]; simp

theorem healStatic_ignores_gain :
    healStaticAmount 100 (healShotMul false false) false = 100 := by
  unfold healStaticAmount healShotMul; dsimp only
  rw [jsRound_eq_of_bounds (n := 100) (by grind) (by grind)]; simp

theorem healCleanse_known :
    (healCleanseOutcome 80 1).amount = 80 ∧ (healCleanseOutcome 80 1).cleansed = true := by
  unfold healCleanseOutcome
  constructor
  · dsimp only
    unfold healAmount; dsimp only
    rw [jsRound_eq_of_bounds (n := 80) (by grind) (by grind)]; simp
  · rfl

theorem applyHeal_known :
    applyHeal 950 1000 200 = 1000 ∧ applyHeal 900 1000 500 = 1000 := by
  unfold applyHeal; grind

theorem applyHeal_le_max (hp maxHp amount : Rat) (h : 0 < maxHp) :
    applyHeal hp maxHp amount ≤ maxHp := by
  unfold applyHeal; simp [h]; grind

theorem applyHeal_ge_hp (hp maxHp amount : Rat) (h : 0 < maxHp) (hle : hp ≤ maxHp)
    (ha : 0 ≤ amount) : hp ≤ applyHeal hp maxHp amount := by
  unfold applyHeal; simp [h]; grind

/-! ### Mana restore -/

theorem manaRecharge_no_penalty (p g : Rat) (c t : Int)
    (h : ¬ 5 < manaLevel t - manaLevel c) :
    manaRecharge p g c t = max 0 (p + g) := by
  unfold manaRecharge; dsimp only
  rw [if_neg h]

theorem manaRecharge_penalty (p g : Rat) (c t : Int)
    (h : 5 < manaLevel t - manaLevel c) (ha : 0 < p + g) :
    manaRecharge p g c t =
      max 0 (p + g - ((manaLevel t - manaLevel c : Int) : Rat) * ((p + g) / 20)) := by
  unfold manaRecharge; dsimp only
  rw [if_pos h]; rw [if_pos ha]

theorem manaRecharge_penalty_nonpos (p g : Rat) (c t : Int)
    (h : 5 < manaLevel t - manaLevel c) (ha : ¬ 0 < p + g) :
    manaRecharge p g c t = max 0 (p + g) := by
  unfold manaRecharge; dsimp only
  rw [if_pos h]; rw [if_neg ha]

theorem manaRecharge_nonneg (p g : Rat) (c t : Int) : 0 ≤ manaRecharge p g c t := by
  unfold manaRecharge; dsimp only
  split
  · split <;> grind
  · grind

theorem manaRecharge_base_known : manaRecharge 100 0 40 40 = 100 := by
  rw [manaRecharge_no_penalty 100 0 40 40 (by decide)]; grind

theorem manaRecharge_gain_known : manaRecharge 100 50 40 40 = 150 := by
  rw [manaRecharge_no_penalty 100 50 40 40 (by decide)]; grind

theorem manaRecharge_diff5_known : manaRecharge 100 0 40 45 = 100 := by
  rw [manaRecharge_no_penalty 100 0 40 45 (by decide)]; grind

theorem manaRecharge_diff6_known : manaRecharge 100 0 40 46 = 70 := by
  rw [manaRecharge_penalty 100 0 40 46 (by decide) (by grind)]
  have hd : manaLevel 46 - manaLevel 40 = 6 := by decide
  rw [hd]; grind

theorem manaRecharge_diff10_known : manaRecharge 100 20 40 50 = 60 := by
  rw [manaRecharge_penalty 100 20 40 50 (by decide) (by grind)]
  have hd : manaLevel 50 - manaLevel 40 = 10 := by decide
  rw [hd]; grind

theorem manaRecharge_zero_power : manaRecharge 0 0 40 50 = 0 := by
  rw [manaRecharge_penalty_nonpos 0 0 40 50 (by decide) (by grind)]; grind

theorem manaRecharge_negative_power : manaRecharge (-50) 0 40 50 = 0 := by
  rw [manaRecharge_penalty_nonpos (-50) 0 40 50 (by decide) (by grind)]; grind

theorem manaHeal_known :
    applyMana 50 500 (manaHealAmount 100) = 150 ∧
      applyMana 450 500 (manaHealAmount 100) = 500 := by
  have h100 : jsRound 100 = 100 := jsRound_eq_of_bounds (n := 100) (by grind) (by grind)
  constructor <;> (unfold applyMana manaHealAmount; rw [h100]; grind)

theorem manaHealPercent_known :
    manaHealPercentAmount 500 10 = 50 ∧ manaHealPercentAmount 1000 33 = 330 ∧
      manaHealPercentAmount 100 2.5 = 3 := by
  refine ⟨?_, ?_, ?_⟩
  · unfold manaHealPercentAmount; rw [jsRound_eq_of_bounds (n := 50) (by grind) (by grind)]; simp
  · unfold manaHealPercentAmount; rw [jsRound_eq_of_bounds (n := 330) (by grind) (by grind)]; simp
  · unfold manaHealPercentAmount; rw [jsRound_eq_of_bounds (n := 3) (by grind) (by grind)]; simp

theorem applyMana_le_max (mp maxMp delta : Rat) (h : 0 < maxMp) :
    applyMana mp maxMp delta ≤ maxMp := by
  unfold applyMana; simp [h]; grind

/-! ### Combat points and balance -/

theorem cpHeal_known :
    applyCpHeal 20 100 50 = 70 ∧ applyCpHeal 90 100 150 = 100 := by
  have h50 : jsRound 50 = 50 := jsRound_eq_of_bounds (n := 50) (by grind) (by grind)
  have h150 : jsRound 150 = 150 := jsRound_eq_of_bounds (n := 150) (by grind) (by grind)
  constructor <;> (unfold applyCpHeal cpHealAmount; simp only [h50, h150]; grind)

theorem cpHeal_le_max (cp maxCp power : Rat) (h : 0 < maxCp) :
    applyCpHeal cp maxCp power ≤ maxCp := by
  unfold applyCpHeal; simp [h]; grind

theorem cpDamage_le_cp (cp maxCp pct : Rat) (hcp : 0 ≤ cp)
    (hy : 0 ≤ ((jsRound (maxCp * max 0 pct / 100) : Int) : Rat)) :
    cpDamage cp maxCp pct ≤ cp := by
  unfold cpDamage; dsimp only
  have hmin0 : 0 ≤ min cp (((jsRound (maxCp * max 0 pct / 100) : Int) : Rat)) := by grind
  by_cases hz : 0 ≤ cp - min cp (((jsRound (maxCp * max 0 pct / 100) : Int) : Rat))
  · have hm : max 0 (cp - min cp (((jsRound (maxCp * max 0 pct / 100) : Int) : Rat))) =
        cp - min cp (((jsRound (maxCp * max 0 pct / 100) : Int) : Rat)) := by grind
    rw [hm]; grind
  · have hm : max 0 (cp - min cp (((jsRound (maxCp * max 0 pct / 100) : Int) : Rat))) = 0 := by grind
    rw [hm]; exact hcp

theorem cpDamage_nonneg (cp maxCp pct : Rat) : 0 ≤ cpDamage cp maxCp pct := by
  unfold cpDamage; grind

theorem balanceHp_alive_known (m : PartyMember) (h : memberAlive m = true)
    (avg : Rat) (n : Int)
    (hlo : (n : Rat) ≤ (m.maxHp : Rat) * avg) (hhi : (m.maxHp : Rat) * avg < (n : Rat) + 1) :
    balanceHp m avg = Int.toNat n := by
  unfold balanceHp; simp [h]
  rw [jsFloor_eq_of_bounds (n := n) hlo hhi]

theorem balanceHp_known :
    balanceHp { id := 1, hp := 100, maxHp := 200, alive := true } 0.5 = 100 ∧
      balanceHp { id := 1, hp := 100, maxHp := 200, alive := true } 0.3 = 60 ∧
      balanceHp { id := 2, hp := 10, maxHp := 100, alive := true } 0.3 = 30 ∧
      balanceHp { id := 2, hp := 0, maxHp := 100, alive := false } 1 = 0 := by
  have h1 : memberAlive { id := 1, hp := 100, maxHp := 200, alive := true } = true := by decide
  have h2 : memberAlive { id := 2, hp := 10, maxHp := 100, alive := true } = true := by decide
  have h3 : memberAlive { id := 2, hp := 0, maxHp := 100, alive := false } = false := by decide
  refine ⟨?_, ?_, ?_, ?_⟩
  · rw [balanceHp_alive_known _ h1 0.5 100 (by grind) (by grind)]; decide
  · rw [balanceHp_alive_known _ h1 0.3 60 (by grind) (by grind)]; decide
  · rw [balanceHp_alive_known _ h2 0.3 30 (by grind) (by grind)]; decide
  · unfold balanceHp; simp [h3]

theorem balanceAverage_nil : balanceAverage [] = 0 := by
  unfold balanceAverage; simp

theorem balanceAverage_dead_only (d : PartyMember) (hd : memberAlive d = false) :
    balanceAverage [d] = 0 := by
  unfold balanceAverage; simp [hd]

theorem giveSp_known : giveSpAmount 100 = 100 ∧ giveSpAmount 100.5 = 101 := by
  have h1 : jsRound 100 = 100 := jsRound_eq_of_bounds (n := 100) (by grind) (by grind)
  have h2 : jsRound 100.5 = 101 := jsRound_eq_of_bounds (n := 101) (by grind) (by grind)
  constructor <;> (unfold giveSpAmount; first | rw [h1]; simp | rw [h2]; simp)

/-! ### Cast timeline -/

theorem castHitTime_static (base speed : Nat) (m sp : Bool) :
    castHitTime base speed m sp true = base := by
  unfold castHitTime; simp

theorem castHitTime_min500 (base speed : Nat) (m sp : Bool) (h : 500 ≤ base) :
    500 ≤ castHitTime base speed m sp false := by
  unfold castHitTime
  have hs : ¬ false = true := by simp
  rw [if_neg hs]
  dsimp only
  by_cases hc : (m && sp) = true
  · rw [if_pos hc]; rw [if_pos h]; grind
  · rw [if_neg hc]; rw [if_pos h]; grind

theorem castHitTime_under500 (base speed : Nat) (m sp : Bool) (h : base < 500) :
    castHitTime base speed m sp false =
      (if (m && sp) = true then
        ((Rat.floor ((((base : Rat) / (speed : Rat)) * 333) * 7 / 10) : Int) : Rat)
       else ((base : Rat) / (speed : Rat)) * 333) := by
  unfold castHitTime
  have h500 : ¬ 500 ≤ base := by omega
  simp [h500]

theorem castCoolTime_static (base speed : Nat) (m sp : Bool) :
    castCoolTime base speed m sp true = base := by
  unfold castCoolTime; simp

theorem castCoolTime_zero_base (speed : Nat) (m sp st : Bool) :
    castCoolTime 0 speed m sp st = 0 := by
  unfold castCoolTime; simp

theorem castCoolTime_known :
    castCoolTime 3000 333 true false false = 3000 ∧
      castCoolTime 3000 333 true true false = 2100 ∧
      castCoolTime 3000 333 false true false = 3000 ∧
      castCoolTime 1000 500 true false false = 666 ∧
      castCoolTime 3000 333 true true true = 3000 ∧
      castCoolTime 0 333 true true false = 0 := by
  unfold castCoolTime; decide

theorem castCoolTime_nonneg (base speed : Nat) (m sp st : Bool) :
    0 ≤ castCoolTime base speed m sp st := by
  unfold castCoolTime; dsimp only; split <;> exact Nat.zero_le _

theorem skillMpCost_known :
    skillMpCost 9 1 1 = 9 ∧ skillMpCost 10.5 1 1 = 10 ∧ skillMpCost 10 1.2 1 = 12 ∧
      skillMpCost 10 1 0.5 = 5 ∧ skillMpCost 77 1 1 = 77 := by
  unfold skillMpCost
  refine ⟨?_, ?_, ?_, ?_, ?_⟩ <;>
    exact jsFloor_eq_of_bounds (n := _) (by grind) (by grind)

/-! ### Cleanse, negate, cancel and bane -/

def cleanseEffectList : List CleanEffect :=
  [ { key := "stun", category := "stun", skillId := some 100, level := 1, dispellable := true },
    { key := "poison", category := "poison", skillId := some 101, level := 2, dispellable := true },
    { key := "passive_buff", category := "buff", skillId := some 102, level := 5, dispellable := false },
    { key := "bleed", category := "bleed", skillId := some 103, level := 3, dispellable := true } ]

theorem cleanse_category_known :
    (cleanseRemoved cleanseEffectList { category := some "stun" }).map (fun e => e.key) = ["stun"] ∧
      (cleanseKept cleanseEffectList { category := some "stun" }).map (fun e => e.key) =
        ["poison", "passive_buff", "bleed"] := by
  decide

theorem cleanse_skillId_known :
    (cleanseRemoved cleanseEffectList { skillId := some 101 }).map (fun e => e.key) = ["poison"] ∧
      (cleanseRemoved cleanseEffectList { skillId := some 102 }).map (fun e => e.key) =
        ["passive_buff"] := by
  decide

theorem cleanse_maxLevel_known :
    (cleanseRemoved cleanseEffectList
        { category := some "poison", maxLevel := some 1 }).map (fun e => e.key) = [] ∧
      (cleanseRemoved cleanseEffectList
        { category := some "bleed", maxLevel := some 3 }).map (fun e => e.key) = ["bleed"] := by
  decide

theorem cleanse_ignores_dispellable :
    (cleanseRemoved cleanseEffectList { category := some "buff" }).map (fun e => e.key) =
        ["passive_buff"] := by
  decide

theorem cleanse_maxLevel_inclusive :
    cleanseMatches { key := "bleed", category := "bleed", level := 3 }
        { category := some "bleed", maxLevel := some 3 } = true ∧
      cleanseMatches { key := "bleed", category := "bleed", level := 3 }
        { category := some "bleed", maxLevel := some 2 } = false := by
  decide

theorem inferNegateType_known :
    inferNegateType { key := "shock", category := "SHOCK", debuff := true } = "STUN" ∧
      inferNegateType { key := "physical_mute", category := "PHYSICAL_MUTE", debuff := true } = "MUTE" ∧
      inferNegateType { key := "patk", category := "PATK", debuff := false } = "BUFF" := by
  decide

theorem negate_stun_shock : negateMatches { key := "shock", category := "SHOCK", dispellable := true, magicLevel := 30 } ["STUN"] 0 = true := by
  decide

theorem negate_mute_both : negateMatches { key := "physical_mute", category := "PHYSICAL_MUTE", dispellable := true, magicLevel := 40 } ["MUTE"] 0 = true := by
  decide

theorem negate_skips_nondispellable : negateMatches { key := "passive", category := "BUFF", dispellable := false, magicLevel := 0 } ["BUFF"] 0 = false := by
  decide

theorem negate_power_gate_pass : negateMatches { key := "patk", category := "PATK", dispellable := true, level := 6, magicLevel := 90 } ["BUFF"] 6 = true := by
  decide

theorem negate_power_gate_fail : negateMatches { key := "high", category := "BUFF", dispellable := true, level := 7, magicLevel := 20 } ["BUFF"] 6 = false := by
  decide

theorem negate_requires_dispellable (e : CleanEffect) (stats : List String) (p : Nat)
    (h : e.dispellable = false) : negateMatches e stats p = false := by
  unfold negateMatches; simp [h]

theorem cancelRate_known :
    cancelRate 0 = 75 ∧ cancelRate 1 = 75 ∧ cancelRate 5 = 75 ∧
      cancelRate 10 = 50 ∧ cancelRate 15 = 25 ∧ cancelRate 40 = 25 := by
  unfold cancelRate; grind

theorem cancelRate_bounds (level : Nat) :
    25 ≤ cancelRate level ∧ cancelRate level ≤ 75 := by
  unfold cancelRate; constructor <;> grind

theorem cancelRollHit_iff (e : CleanEffect) (roll : Rat) :
    cancelRollHit e roll = true ↔
      cancelCandidate e = true ∧ roll * 100 < cancelRate e.level := by
  unfold cancelRollHit
  rw [Bool.and_eq_true_iff, decide_eq_true_eq]

theorem cancelRollHit_level1 :
    cancelRollHit { key := "b", level := 1 } 0.1 = true ∧
      cancelRollHit { key := "b", level := 1 } 0.9 = false := by
  constructor
  · rw [cancelRollHit_iff]
    exact ⟨by decide, by unfold cancelRate; grind⟩
  · cases h : cancelRollHit { key := "b", level := 1 } 0.9 with
    | false => rfl
    | true =>
        rw [cancelRollHit_iff] at h
        unfold cancelRate at h
        grind

theorem cancelCandidate_guards :
    cancelCandidate { key := "d", debuff := true, dispellable := true } = false ∧
      cancelCandidate { key := "p", debuff := false, dispellable := false } = false ∧
      cancelCandidate { key := "b", debuff := false, dispellable := true } = true := by
  decide

theorem baneRate_known :
    baneRate 0 = 95 ∧ baneRate 1 = 90 ∧ baneRate 2 = 60 ∧
      baneRate 5 = 40 ∧ baneRate 10 = 40 := by
  unfold baneRate; grind

theorem baneRate_bounds (level : Nat) : 40 ≤ baneRate level ∧ baneRate level ≤ 95 := by
  unfold baneRate; constructor <;> grind

theorem baneRollHit_iff (e : CleanEffect) (family : String) (level : Nat) (roll : Rat) :
    baneRollHit e family level roll = true ↔
      baneCandidate e family = true ∧ roll * 100 < baneRate level := by
  unfold baneRollHit
  rw [Bool.and_eq_true_iff, decide_eq_true_eq]

theorem bane_hit_known :
    baneRollHit { key := "shield", stackFamily := some "shield" } "shield" 1 0.5 = true ∧
      baneRollHit { key := "shield", stackFamily := some "shield" } "shield" 5 0.9 = false ∧
      baneRollHit { key := "shield", stackFamily := some "shield", debuff := true } "shield" 0 0.1 = false ∧
      baneRollHit { key := "shield", stackFamily := some "shield", dispellable := false } "shield" 0 0.1 = false := by
  refine ⟨?_, ?_, ?_, ?_⟩
  · rw [baneRollHit_iff]; exact ⟨by decide, by unfold baneRate; grind⟩
  · cases h : baneRollHit { key := "shield", stackFamily := some "shield" } "shield" 5 0.9 with
    | false => rfl
    | true => rw [baneRollHit_iff] at h; unfold baneRate at h; grind
  · decide
  · decide

/-! ### Toggles -/

theorem toggleMpDrain_known :
    toggleMpDrain 1 2 true 3000 = 0 ∧ toggleMpDrain 8 2 true 3000 = 5.6 ∧
      toggleMpDrain 15 2 true 3000 = 11.2 ∧ toggleMpDrain 20 5 false 3000 = 5 ∧
      toggleMpDrain 20 2 true 1500 = 7.6 := by
  unfold toggleMpDrain; grind

theorem toggleStop_seated_known :
    toggleStop true false false 100 100 100 2 0 = true := by
  unfold toggleStop; simp

theorem toggleStop_full_hp (requiresSeated seated : Bool) (hp maxHp mp mpDrain hpDrain : Rat)
    (hfull : maxHp ≤ hp) :
    toggleStop requiresSeated seated true hp maxHp mp mpDrain hpDrain = true := by
  unfold toggleStop
  have hd : decide (maxHp ≤ hp) = true := decide_eq_true_eq.mpr hfull
  simp [hd]

theorem toggleStop_full_hp_known :
    toggleStop false false true 100 100 100 2 0 = true := by
  apply toggleStop_full_hp; grind

theorem toggleStop_mp_insufficient (requiresSeated seated stopAtFullHp : Bool)
    (hp maxHp mp hpDrain mpDrain : Rat) (h : mp < mpDrain) :
    toggleStop requiresSeated seated stopAtFullHp hp maxHp mp mpDrain hpDrain = true := by
  unfold toggleStop
  have hd : decide (mp < mpDrain) = true := decide_eq_true_eq.mpr h
  simp [hd]

theorem toggleStop_mp_insufficient_known :
    toggleStop false false false 50 100 1 2 0 = true := by
  apply toggleStop_mp_insufficient; grind

theorem toggleStop_hp_floor (requiresSeated seated stopAtFullHp : Bool)
    (hp maxHp mp mpDrain hpDrain : Rat) (h : hp - hpDrain ≤ 1) :
    toggleStop requiresSeated seated stopAtFullHp hp maxHp mp mpDrain hpDrain = true := by
  unfold toggleStop
  have hd : decide (hp - hpDrain ≤ 1) = true := decide_eq_true_eq.mpr h
  simp [hd]

theorem toggleStop_hp_floor_known :
    toggleStop false false false 2 100 100 2 1 = true := by
  apply toggleStop_hp_floor; grind

theorem toggleStop_continue (hp maxHp mp mpDrain hpDrain : Rat)
    (h1 : ¬ mp < mpDrain) (h2 : ¬ hp - hpDrain ≤ 1) :
    toggleStop false false false hp maxHp mp mpDrain hpDrain = false := by
  unfold toggleStop
  have d1 : decide (mp < mpDrain) = false := decide_eq_false_iff_not.mpr h1
  have d2 : decide (hp - hpDrain ≤ 1) = false := decide_eq_false_iff_not.mpr h2
  simp [d1, d2]

theorem toggleStop_continue_known :
    toggleStop false false false 50 100 100 2 1 = false := by
  apply toggleStop_continue <;> grind

theorem toggleCanActivate_known :
    toggleCanActivate true false false 100 100 100 0 = true ∧
      toggleCanActivate true false true 100 100 100 0 = false ∧
      toggleCanActivate true false false 100 100 30 50 = false ∧
      toggleCanActivate false false false 100 100 100 0 = false ∧
      toggleCanActivate true true false 100 100 100 0 = false := by
  unfold toggleCanActivate; decide

theorem toggleCanActivate_insufficient_mp (requirementsOk stopAtFullHp fakeDead : Bool)
    (hp maxHp mp initialMp : Rat) (h : mp < initialMp) :
    toggleCanActivate requirementsOk stopAtFullHp fakeDead hp maxHp mp initialMp = false := by
  unfold toggleCanActivate
  have hd : decide (initialMp ≤ mp) = false := decide_eq_false_iff_not.mpr (by grind)
  simp [hd]

/-! ### Periodic hot / mana-hot -/

theorem hotTickAmount_fixed (arr : List Rat) (a power : Rat) (level : Nat) :
    hotTickAmount arr (some a) power level = a := by
  simp [hotTickAmount]

theorem hotTickAmount_power (level : Nat) (power : Rat) :
    hotTickAmount [] none power level = power := by
  simp [hotTickAmount]

theorem hotTickAmount_level1 (arr : List Rat) (power : Rat) :
    hotTickAmount (12 :: arr) none power 1 = 12 := by
  simp [hotTickAmount]

theorem hotTickAmount_known :
    hotTickAmount [0] (some 2) 99 1 = 2 ∧
      hotTickAmount [0] (some 16) 99 1 = 16 ∧
      hotTickAmount [0] (some 1.5) 99 1 = 1.5 ∧
      hotTickAmount [] none 7 5 = 7 := by
  simp [hotTickAmount]

theorem hotOutcome_hot_final :
    hotOutcome .hot 15 1000 15000 20 100 500 0 0 =
      { ticksFired := 15, hp := 400, mp := 0 } := by
  unfold hotOutcome; dsimp only
  have hd : dueTicks 15 1000 15000 = 15 := by decide
  rw [hd, applyHot_eq 20 500 (by decide) 15 100 (by decide)]
  grind

theorem hotOutcome_hot_cap :
    hotOutcome .hot 10 1000 10000 20 90 100 0 0 =
      { ticksFired := 10, hp := 100, mp := 0 } := by
  unfold hotOutcome; dsimp only
  have hd : dueTicks 10 1000 10000 = 10 := by decide
  rw [hd, applyHot_eq 20 100 (by decide) 10 90 (by decide)]
  grind

theorem hotOutcome_stalled_once :
    hotOutcome .hot 3 1000 100000 10 10 100 0 0 =
      { ticksFired := 3, hp := 40, mp := 0 } := by
  unfold hotOutcome; dsimp only
  have hd : dueTicks 3 1000 100000 = 3 := by decide
  rw [hd, applyHot_eq 10 100 (by decide) 3 10 (by decide)]
  grind

theorem hotOutcome_manahot :
    hotOutcome .manaHot 4 5000 20000 15 100 100 10 100 =
      { ticksFired := 4, hp := 100, mp := 70 } := by
  unfold hotOutcome; dsimp only
  have hd : dueTicks 4 5000 20000 = 4 := by decide
  rw [hd, applyManaHot_eq 15 100 (by decide) 4 10 (by decide)]
  grind

theorem hotOutcome_ticksFired (kind : TickKind) (count intervalMs elapsedMs : Nat) (amount : Rat)
    (hp maxHp mp maxMp : Rat) :
    (hotOutcome kind count intervalMs elapsedMs amount hp maxHp mp maxMp).ticksFired =
      dueTicks count intervalMs elapsedMs := by
  unfold hotOutcome
  cases kind <;> rfl

end C4Spec.Proofs.Skills
