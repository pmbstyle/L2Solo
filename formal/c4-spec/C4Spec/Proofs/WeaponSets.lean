import C4Spec.WeaponSets

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.WeaponSets

open C4Spec.WeaponSets
open C4Spec.Rewards
open C4Spec.Rounding

/-! Clean-room proofs for SA passives, SA procs and armor-set bonuses. -/

/-! ### Weapon SA passives -/

theorem sa_catalog_ids : saNames.map (fun p => p.1) = [6584, 6591, 6598, 4681, 4688, 5606, 4824, 2523, 2554] := by
  decide

theorem sa_name_6584 : saName 6584 = some "Basalt Battlehammer - HP Drain" := by decide
theorem sa_name_6591 : saName 6591 = some "Angel Slayer - HP Drain" := by decide
theorem sa_name_6598 : saName 6598 = some "Dragon Hunter Axe - HP Drain" := by decide
theorem sa_name_4681 : saName 4681 = some "Stormbringer - Critical Anger" := by decide
theorem sa_name_5606 : saName 5606 = some "Branch of The Mother Tree - Magic Damage" := by decide
theorem sa_name_2554 : saName 2554 = some "Crimson Sword*Elven Long Sword" := by decide
theorem sa_name_missing : saName 9999 = none := by decide

theorem hpDrain_known :
    hpDrainIds = [6584, 6591, 6598] ∧
      hpDrainCorrection 6584 = 3 ∧ hpDrainCorrection 6591 = 0 ∧ hpDrainCorrection 6598 = 0 ∧
      hpDrainCorrectionApplied 6584 = true ∧ hpDrainCorrectionApplied 6591 = false := by
  decide

theorem effectiveAbsorbDam_known :
    effectiveAbsorbDam 6584 = 3 ∧ effectiveAbsorbDam 6591 = 3 ∧
      effectiveAbsorbDam 6598 = 3 ∧ effectiveAbsorbDam 4681 = 0 := by
  decide

theorem saPvpMul_known :
    saPvpMul 6584 = 21 / 20 ∧ saPvpMul 6591 = 21 / 20 ∧ saPvpMul 6598 = 21 / 20 ∧
      saPvpMul 5606 = 21 / 20 ∧ saPvpMul 4681 = 1 ∧ saPvpMul 4824 = 1 := by
  unfold saPvpMul; grind

theorem saPassiveSkill_known :
    saPassiveSkill 4681 = some (3026, 1) ∧ saPassiveSkill 4688 = some (3023, 2) ∧
      saPassiveSkill 5606 = some (3552, 1) ∧ saPassiveSkill 4824 = none := by
  decide

theorem saConditional_known :
    saConditionalMinEnchant 2554 = some 4 ∧ saConditionalMinEnchant 6584 = none ∧
      saConditionalAdd 2554 3 = 0 ∧ saConditionalAdd 2554 4 = 2 ∧
      saConditionalAdd 2554 5 = 2 ∧ saConditionalAdd 6584 99 = 0 := by
  decide

theorem mergeStats_inline_mem {α : Type} (passive inline : List (String × α))
    (k : String) (v : α) (h : (k, v) ∈ inline) : (k, v) ∈ mergeStats passive inline := by
  unfold mergeStats
  exact List.mem_append_right _ h

theorem mergeStats_passive_mem {α : Type} (passive inline : List (String × α))
    (p : String × α) (hp : p ∈ passive) (hnot : ∀ q ∈ inline, q.1 ≠ p.1) :
    p ∈ mergeStats passive inline := by
  unfold mergeStats
  apply List.mem_append_left
  rw [List.mem_filter]
  refine ⟨hp, ?_⟩
  cases h : inline.any (fun q => q.1 == p.1) with
  | false => rfl
  | true =>
      exfalso
      rcases List.any_eq_true.mp h with ⟨q, hq, hbeq⟩
      exact hnot q hq (beq_iff_eq.mp hbeq)

theorem mergeStats_known :
    mergeStats [] [("absorbDam", (3 : Nat))] = [("absorbDam", 3)] ∧
      mergeStats [("absorbDam", 2), ("pvpPhysDmg", 105)] [("absorbDam", 3)] =
        [("pvpPhysDmg", 105), ("absorbDam", 3)] := by
  decide

/-! ### Weapon SA procs -/

theorem procTriggers_iff (chance : Nat) (roll : Rat) :
    procTriggers chance roll = true ↔ roll * 100 < chance := by
  unfold procTriggers; exact decide_eq_true_iff

theorem proc_chance_known :
    procTriggers 20 0.19 = true ∧ procTriggers 20 0.21 = false ∧
      procTriggers 20 0.2 = false := by
  constructor
  · rw [procTriggers_iff]; grind
  constructor
  · cases h : procTriggers 20 0.21 with
    | false => rfl
    | true => rw [procTriggers_iff] at h; grind
  · cases h : procTriggers 20 0.2 with
    | false => rfl
    | true => rw [procTriggers_iff] at h; grind

theorem criticalDrainHeal_known :
    criticalDrainHeal 500 1000 100 19 = 19 ∧
      criticalDrainHeal 500 1000 10 19 = 10 ∧
      criticalDrainHeal 990 1000 100 19 = 10 := by
  decide

theorem criticalDrainHeal_le_damage (hp maxHp hpDamage critDrain : Nat) :
    criticalDrainHeal hp maxHp hpDamage critDrain ≤ hpDamage := by
  unfold criticalDrainHeal; exact Nat.le_trans (Nat.min_le_left _ _) (Nat.min_le_left _ _)

theorem criticalDrainHeal_le_crit (hp maxHp hpDamage critDrain : Nat) :
    criticalDrainHeal hp maxHp hpDamage critDrain ≤ critDrain := by
  unfold criticalDrainHeal; exact Nat.le_trans (Nat.min_le_left _ _) (Nat.min_le_right _ _)

theorem criticalDrainHeal_le_missing (hp maxHp hpDamage critDrain : Nat) :
    criticalDrainHeal hp maxHp hpDamage critDrain ≤ maxHp - hp := by
  unfold criticalDrainHeal; exact Nat.min_le_right _ _

theorem hpDrain3Pct_known : hpDrain3Pct 100 = 3 ∧ hpDrain3Pct 0 = 0 := by decide

theorem hpDrain3Pct_le (damage : Nat) : hpDrain3Pct damage ≤ damage := by
  unfold hpDrain3Pct; omega

theorem criticalAnger_known :
    criticalAngerAdd 4681 13 = 248 ∧ criticalAngerCost 4681 13 = 12 ∧
      criticalAngerHpAfter 4681 13 = 1 ∧
      criticalAngerAdd 4681 12 = 0 ∧ criticalAngerCost 4681 12 = 0 ∧
      criticalAngerHpAfter 4681 12 = 12 ∧ criticalAngerAdd 4682 13 = 0 := by
  decide

theorem criticalAnger_preserves_one (weaponId hp : Nat) (hw : weaponId = 4681) (h : 12 < hp) :
    1 ≤ criticalAngerHpAfter weaponId hp := by
  unfold criticalAngerHpAfter criticalAngerCost
  simp [hw, h]; omega

theorem magicProcChance_known : magicProcChance 5606 = 30 ∧ magicProcChance 4681 = 0 := by decide

theorem magicProcExtra_known : magicProcExtra 10 8 50 = 145.6 := by
  unfold magicProcExtra; grind

theorem magicProcExtra_nonneg (root power mDef : Rat) (hr : 0 ≤ root) (hp : 0 ≤ power)
    (hm : 0 < mDef) : 0 ≤ magicProcExtra root power mDef := by
  unfold magicProcExtra
  have h1 : 0 ≤ 91 * root * power := by
    have a : 0 ≤ 91 * root := Rat.mul_nonneg (by decide) hr
    exact Rat.mul_nonneg a hp
  rw [Rat.div_def]
  exact Rat.mul_nonneg h1 (Rat.le_of_lt (Rat.inv_pos.mpr hm))

theorem magicProcExtra_zero_power (root mDef : Rat) : magicProcExtra root 0 mDef = 0 := by
  unfold magicProcExtra; grind

theorem magicParalyze_data_known :
    magicParalyzeAbnormalTimeMs = 120000 ∧ magicParalyzeActivateRate = 20 ∧
      magicParalyzeLvBonusRate = 1 ∧
      magicParalyzeSkillLevels 3075 = some [(1, 64), (2, 67)] ∧
      magicParalyzeSkillLevels 3079 =
        some [(1, 46), (2, 49), (3, 52), (4, 55), (5, 28), (6, 61)] ∧
      magicParalyzeSkillLevels 4270 = none := by decide

theorem magicParalyze_bindings_known :
    magicParalyzeItemBindings 5639 = some (3075, 1, 5) ∧
      magicParalyzeItemBindings 6315 = some (3079, 3, 5) ∧
      magicParalyzeItemBindings 7718 = some (3079, 3, 5) ∧
      magicParalyzeItemBindings 9999 = none := by decide

/-! ### Armor set bonuses -/

theorem armorSet_skills : armorSets.map (fun s => s.skillId) = [3500, 3501, 3502, 3503, 3504, 3505, 3506, 3507] := by
  decide

theorem armorSet_names : armorSets.map (fun s => s.name) =
    ["Wooden Breastplate Set", "Devotion Robe Set", "Mithril Breastplate Set",
     "Reinforced Leather Set", "Knowledge Set", "Manticore Skin Set",
     "Brigandine Set", "Mithril Robe Set"] := by
  decide

theorem armorSet_lookup_known :
    (lookupSetByName "Wooden Breastplate Set").map (fun s => (s.chest, s.legs, s.head, s.skillId, s.shield)) =
        some (23, 2386, 43, 3500, 0) ∧
      (lookupSetByName "Mithril Breastplate Set").map (fun s => (s.shield, s.shieldSkillId)) =
        some (628, 3543) ∧
      (lookupSetByName "Brigandine Set").map (fun s => (s.shield, s.shieldSkillId)) =
        some (2493, 3544) := by
  decide

theorem setActive_iff (s : ArmorSet) (equipped : List Nat) :
    setActive s equipped = true ↔ ∀ p ∈ requiredParts s, p ∈ equipped := by
  unfold setActive
  rw [List.all_eq_true]
  constructor
  · intro h p hp; exact decide_eq_true_eq.mp (h p hp)
  · intro h p hp; exact decide_eq_true_eq.mpr (h p hp)

theorem setActive_mono (s : ArmorSet) (eq1 eq2 : List Nat)
    (hsub : ∀ p ∈ eq1, p ∈ eq2) (h : setActive s eq1 = true) : setActive s eq2 = true := by
  rw [setActive_iff] at h ⊢
  intro p hp
  exact hsub p (h p hp)

theorem setActive_known :
    (lookupSetByName "Wooden Breastplate Set").map (fun s => setActive s [23, 2386, 43]) = some true ∧
      (lookupSetByName "Wooden Breastplate Set").map (fun s => setActive s [23, 43]) = some false ∧
      (lookupSetByName "Mithril Breastplate Set").map (fun s => setActive s [58, 59, 47]) = some true ∧
      (lookupSetByName "Mithril Breastplate Set").map (fun s => setActive s [58, 59, 47, 628]) = some true := by
  decide

theorem armorSets_active_on_parts :
    armorSets.all (fun s => setActive s (requiredParts s)) = true := by
  decide

theorem armorSets_missing_head_inactive :
    armorSets.all (fun s => setActive s [s.chest, s.legs]) = false := by
  decide

theorem activeSets_mem_iff (eq : List Nat) (s : ArmorSet) :
    s ∈ activeSets eq ↔ s ∈ armorSets ∧ setActive s eq = true := by
  unfold activeSets
  rw [List.mem_filter]

theorem activeSets_subset (eq : List Nat) (s : ArmorSet) (h : s ∈ activeSets eq) :
    s ∈ armorSets := ((activeSets_mem_iff eq s).mp h).1

theorem shield_known :
    (lookupSetByName "Wooden Breastplate Set").map (fun s => (shieldRequired s [23, 2386, 43], shieldSkillSelected s [23, 2386, 43])) = some (0, 0) ∧
      (lookupSetByName "Mithril Breastplate Set").map (fun s => (shieldRequired s [58, 59, 47], shieldSkillSelected s [58, 59, 47])) = some (0, 0) ∧
      (lookupSetByName "Mithril Breastplate Set").map (fun s => (shieldRequired s [58, 59, 47, 628], shieldSkillSelected s [58, 59, 47, 628])) = some (628, 3543) ∧
      (lookupSetByName "Brigandine Set").map (fun s => (shieldRequired s [352, 2378, 2411, 2493], shieldSkillSelected s [352, 2378, 2411, 2493])) = some (2493, 3544) := by
  decide

theorem shieldRequired_mem (s : ArmorSet) (eq : List Nat) (h : shieldRequired s eq ≠ 0) :
    s.shield ∈ eq := by
  unfold shieldRequired at h
  by_cases hc : s.shield ≠ 0 ∧ s.shield ∈ eq
  · exact hc.2
  · simp [hc] at h

theorem set_stats_known :
    reflectDamOfSet 3551 = 5 ∧ reflectDamOfSet 3500 = 0 ∧
      absorbDamOfSet 3538 = 3 ∧ absorbDamOfSet 3500 = 0 := by
  decide

theorem setWeaponConditional_known :
    setWeaponConditionalApplies "Weapon.Bow" = true ∧
      setWeaponConditionalApplies "Weapon.Sword" = false := by
  decide

/-! ## General SA, proc and armor-set characterizations (Goal v14 second wave) -/

theorem hpDrainCorrection_eq_iff (selfId : Nat) :
    hpDrainCorrection selfId = 3 ↔ selfId = 6584 := by
  unfold hpDrainCorrection
  by_cases h : selfId = 6584 <;> simp [h]

theorem hpDrainCorrection_eq_zero_iff (selfId : Nat) :
    hpDrainCorrection selfId = 0 ↔ selfId ≠ 6584 := by
  unfold hpDrainCorrection
  by_cases h : selfId = 6584 <;> simp [h]

theorem hpDrainCorrection_bounds (selfId : Nat) :
    hpDrainCorrection selfId = 0 ∨ hpDrainCorrection selfId = 3 := by
  unfold hpDrainCorrection
  by_cases h : selfId = 6584 <;> simp [h]

theorem hpDrainCorrection_le_three (selfId : Nat) : hpDrainCorrection selfId ≤ 3 := by
  rcases hpDrainCorrection_bounds selfId with h | h <;> omega

theorem hpDrainCorrectionApplied_iff (selfId : Nat) :
    hpDrainCorrectionApplied selfId = true ↔ selfId = 6584 := by
  unfold hpDrainCorrectionApplied
  exact beq_iff_eq

theorem effectiveAbsorbDam_bounds (selfId : Nat) :
    effectiveAbsorbDam selfId = 0 ∨ effectiveAbsorbDam selfId = 3 := by
  unfold effectiveAbsorbDam hpDrainCorrection
  by_cases h1 : selfId = 6591
  · simp [saInlineAbsorbDam, h1]
  · by_cases h2 : selfId = 6598
    · simp [saInlineAbsorbDam, h1, h2]
    · by_cases h3 : selfId = 6584
      · simp [saInlineAbsorbDam, h1, h2, h3]
      · simp [saInlineAbsorbDam, h1, h2, h3]

theorem effectiveAbsorbDam_eq_three_iff (selfId : Nat) :
    effectiveAbsorbDam selfId = 3 ↔
      selfId = 6584 ∨ selfId = 6591 ∨ selfId = 6598 := by
  unfold effectiveAbsorbDam hpDrainCorrection
  by_cases h1 : selfId = 6591
  · simp [saInlineAbsorbDam, h1]
  · by_cases h2 : selfId = 6598
    · simp [saInlineAbsorbDam, h1, h2]
    · by_cases h3 : selfId = 6584
      · simp [saInlineAbsorbDam, h1, h2, h3]
      · simp [saInlineAbsorbDam, h1, h2, h3]

theorem effectiveAbsorbDam_eq_zero_iff (selfId : Nat) :
    effectiveAbsorbDam selfId = 0 ↔
      selfId ≠ 6584 ∧ selfId ≠ 6591 ∧ selfId ≠ 6598 := by
  constructor
  · intro h
    have h3 : effectiveAbsorbDam selfId ≠ 3 := by rw [h]; decide
    constructor
    · intro h1; exact h3 ((effectiveAbsorbDam_eq_three_iff selfId).mpr (Or.inl h1))
    · constructor
      · intro h2; exact h3 ((effectiveAbsorbDam_eq_three_iff selfId).mpr (Or.inr (Or.inl h2)))
      · intro h4; exact h3 ((effectiveAbsorbDam_eq_three_iff selfId).mpr (Or.inr (Or.inr h4)))
  · intro h
    rcases effectiveAbsorbDam_bounds selfId with h0 | h3
    · exact h0
    · exfalso
      rcases (effectiveAbsorbDam_eq_three_iff selfId).mp h3 with h1 | h2 | h4
      · exact h.1 h1
      · exact h.2.1 h2
      · exact h.2.2 h4

theorem saPvpMul_eq_iff (selfId : Nat) :
    saPvpMul selfId = 21 / 20 ↔
      selfId = 6584 ∨ selfId = 6591 ∨ selfId = 6598 ∨ selfId = 5606 := by
  unfold saPvpMul
  by_cases h : selfId = 6584 ∨ selfId = 6591 ∨ selfId = 6598 ∨ selfId = 5606
  · rw [if_pos h]; exact ⟨fun _ => h, fun _ => rfl⟩
  · rw [if_neg h]
    constructor
    · intro heq; exact absurd heq (by grind)
    · intro hh; exact absurd hh h

theorem saPvpMul_eq_one_iff (selfId : Nat) :
    saPvpMul selfId = 1 ↔
      selfId ≠ 6584 ∧ selfId ≠ 6591 ∧ selfId ≠ 6598 ∧ selfId ≠ 5606 := by
  unfold saPvpMul
  by_cases h : selfId = 6584 ∨ selfId = 6591 ∨ selfId = 6598 ∨ selfId = 5606
  · rw [if_pos h]
    constructor
    · intro heq; exact absurd heq (by grind)
    · intro hh
      rcases hh with ⟨h1, h2, h3, h4⟩
      rcases h with h' | h' | h' | h'
      · exact absurd h' h1
      · exact absurd h' h2
      · exact absurd h' h3
      · exact absurd h' h4
  · rw [if_neg h]
    constructor
    · intro _
      constructor
      · intro h1; exact h (Or.inl h1)
      · constructor
        · intro h2; exact h (Or.inr (Or.inl h2))
        · constructor
          · intro h3; exact h (Or.inr (Or.inr (Or.inl h3)))
          · intro h4; exact h (Or.inr (Or.inr (Or.inr h4)))
    · intro _; rfl

theorem saPvpMul_bounds (selfId : Nat) :
    1 ≤ saPvpMul selfId ∧ saPvpMul selfId ≤ 21 / 20 := by
  unfold saPvpMul
  by_cases h : selfId = 6584 ∨ selfId = 6591 ∨ selfId = 6598 ∨ selfId = 5606 <;>
    simp [h] <;> grind

theorem saConditionalMinEnchant_eq_some_iff (selfId m : Nat) :
    saConditionalMinEnchant selfId = some m ↔ selfId = 2554 ∧ m = 4 := by
  unfold saConditionalMinEnchant
  by_cases h : selfId = 2554
  · subst h; simp [eq_comm]
  · simp [h]

theorem saConditionalMinEnchant_eq_none_iff (selfId : Nat) :
    saConditionalMinEnchant selfId = none ↔ selfId ≠ 2554 := by
  unfold saConditionalMinEnchant
  by_cases h : selfId = 2554 <;> simp [h]

theorem saConditionalAdd_eq_iff (selfId enchantLevel : Nat) :
    saConditionalAdd selfId enchantLevel =
      (if selfId = 2554 ∧ 4 ≤ enchantLevel then 2 else 0) := by
  unfold saConditionalAdd saConditionalMinEnchant
  by_cases h : selfId = 2554
  · subst h; simp
  · simp [h]

theorem saConditionalAdd_eq_two_iff (selfId enchantLevel : Nat) :
    saConditionalAdd selfId enchantLevel = 2 ↔
      selfId = 2554 ∧ 4 ≤ enchantLevel := by
  rw [saConditionalAdd_eq_iff]
  by_cases h : selfId = 2554 ∧ 4 ≤ enchantLevel <;> simp [h]

theorem saConditionalAdd_eq_zero_iff (selfId enchantLevel : Nat) :
    saConditionalAdd selfId enchantLevel = 0 ↔
      selfId ≠ 2554 ∨ enchantLevel < 4 := by
  rw [saConditionalAdd_eq_iff]
  by_cases h : selfId = 2554 ∧ 4 ≤ enchantLevel
  · rw [if_pos h]
    constructor
    · intro h0; exact absurd h0 (by decide)
    · intro hh; rcases hh with h1 | h2
      · exact absurd h.1 h1
      · omega
  · rw [if_neg h]
    constructor
    · intro _; by_cases hw : selfId = 2554
      · right; omega
      · left; exact hw
    · intro _; rfl

theorem saConditionalAdd_bounds (selfId enchantLevel : Nat) :
    saConditionalAdd selfId enchantLevel = 0 ∨
      saConditionalAdd selfId enchantLevel = 2 := by
  rw [saConditionalAdd_eq_iff]
  by_cases h : selfId = 2554 ∧ 4 ≤ enchantLevel <;> simp [h]

theorem saConditionalAdd_le_two (selfId enchantLevel : Nat) :
    saConditionalAdd selfId enchantLevel ≤ 2 := by
  rcases saConditionalAdd_bounds selfId enchantLevel with h | h <;> omega

theorem saConditionalAdd_mono_enchant (selfId e1 e2 : Nat) (h : e1 ≤ e2) :
    saConditionalAdd selfId e1 ≤ saConditionalAdd selfId e2 := by
  rw [saConditionalAdd_eq_iff, saConditionalAdd_eq_iff]
  by_cases h2 : selfId = 2554 ∧ 4 ≤ e2
  · by_cases h4 : 4 ≤ e1
    · have h1 : selfId = 2554 ∧ 4 ≤ e1 := ⟨h2.1, h4⟩
      rw [if_pos h1, if_pos h2]; omega
    · have h1 : ¬ (selfId = 2554 ∧ 4 ≤ e1) := by omega
      rw [if_neg h1, if_pos h2]; omega
  · have h1 : ¬ (selfId = 2554 ∧ 4 ≤ e1) := by omega
    rw [if_neg h1, if_neg h2]; omega

/-! ### Critical Drain, HP Drain and Critical Anger -/

theorem criticalDrainHeal_eq_min (hp maxHp hpDamage critDrain : Nat) :
    criticalDrainHeal hp maxHp hpDamage critDrain =
      min (min hpDamage critDrain) (maxHp - hp) := rfl

theorem criticalDrainHeal_pos_iff (hp maxHp hpDamage critDrain : Nat) :
    0 < criticalDrainHeal hp maxHp hpDamage critDrain ↔
      0 < hpDamage ∧ 0 < critDrain ∧ hp < maxHp := by
  unfold criticalDrainHeal
  rw [Nat.lt_min, Nat.lt_min]
  constructor
  · rintro ⟨⟨h1, h2⟩, h3⟩
    exact ⟨h1, h2, by omega⟩
  · rintro ⟨h1, h2, h3⟩
    exact ⟨⟨h1, h2⟩, by omega⟩

theorem criticalDrainHeal_zero_iff (hp maxHp hpDamage critDrain : Nat) :
    criticalDrainHeal hp maxHp hpDamage critDrain = 0 ↔
      hpDamage = 0 ∨ critDrain = 0 ∨ maxHp ≤ hp := by
  unfold criticalDrainHeal
  rw [Nat.min_eq_zero_iff, Nat.min_eq_zero_iff]
  constructor
  · intro h
    rcases h with h | h
    · rcases h with h | h
      · exact Or.inl h
      · exact Or.inr (Or.inl h)
    · exact Or.inr (Or.inr (Nat.sub_eq_zero_iff_le.mp h))
  · intro h
    rcases h with h | h | h
    · exact Or.inl (Or.inl h)
    · exact Or.inl (Or.inr h)
    · exact Or.inr (Nat.sub_eq_zero_iff_le.mpr h)

theorem criticalDrainHeal_eq_hpDamage_iff (hp maxHp hpDamage critDrain : Nat) :
    criticalDrainHeal hp maxHp hpDamage critDrain = hpDamage ↔
      hpDamage ≤ critDrain ∧ hpDamage ≤ maxHp - hp := by
  unfold criticalDrainHeal
  constructor
  · intro h
    have h1 : min (min hpDamage critDrain) (maxHp - hp) ≤ min hpDamage critDrain :=
      Nat.min_le_left _ _
    have h2 : min (min hpDamage critDrain) (maxHp - hp) ≤ maxHp - hp :=
      Nat.min_le_right _ _
    have h3 : min hpDamage critDrain ≤ hpDamage := Nat.min_le_left _ _
    have h4 : min hpDamage critDrain ≤ critDrain := Nat.min_le_right _ _
    have hle2 : hpDamage ≤ maxHp - hp := by omega
    have hle1 : hpDamage ≤ critDrain := by omega
    exact ⟨hle1, hle2⟩
  · rintro ⟨h1, h2⟩
    have hm : min hpDamage critDrain = hpDamage := Nat.min_eq_left h1
    rw [hm, Nat.min_eq_left h2]

theorem criticalDrainHeal_eq_crit_iff (hp maxHp hpDamage critDrain : Nat) :
    criticalDrainHeal hp maxHp hpDamage critDrain = critDrain ↔
      critDrain ≤ hpDamage ∧ critDrain ≤ maxHp - hp := by
  unfold criticalDrainHeal
  constructor
  · intro h
    have h1 : min (min hpDamage critDrain) (maxHp - hp) ≤ min hpDamage critDrain :=
      Nat.min_le_left _ _
    have h2 : min (min hpDamage critDrain) (maxHp - hp) ≤ maxHp - hp :=
      Nat.min_le_right _ _
    have h3 : min hpDamage critDrain ≤ hpDamage := Nat.min_le_left _ _
    have h4 : min hpDamage critDrain ≤ critDrain := Nat.min_le_right _ _
    have hle2 : critDrain ≤ maxHp - hp := by omega
    have hle1 : critDrain ≤ hpDamage := by omega
    exact ⟨hle1, hle2⟩
  · rintro ⟨h1, h2⟩
    rw [Nat.min_eq_right h1, Nat.min_eq_left h2]

theorem criticalDrainHeal_eq_missing_iff (hp maxHp hpDamage critDrain : Nat) :
    criticalDrainHeal hp maxHp hpDamage critDrain = maxHp - hp ↔
      maxHp - hp ≤ hpDamage ∧ maxHp - hp ≤ critDrain := by
  unfold criticalDrainHeal
  constructor
  · intro h
    have h1 : min (min hpDamage critDrain) (maxHp - hp) ≤ min hpDamage critDrain :=
      Nat.min_le_left _ _
    have h2 : min hpDamage critDrain ≤ hpDamage := Nat.min_le_left _ _
    have h3 : min hpDamage critDrain ≤ critDrain := Nat.min_le_right _ _
    exact ⟨by omega, by omega⟩
  · rintro ⟨h1, h2⟩
    have hmin : maxHp - hp ≤ min hpDamage critDrain := Nat.le_min.mpr ⟨h1, h2⟩
    rw [Nat.min_eq_right hmin]

theorem hpDrain3Pct_eq_iff (damage q : Nat) :
    hpDrain3Pct damage = q ↔ 100 * q ≤ damage * 3 ∧ damage * 3 < 100 * (q + 1) := by
  unfold hpDrain3Pct
  have hmod := Nat.mod_lt (damage * 3) (by decide : 0 < 100)
  have hadd := Nat.div_add_mod (damage * 3) 100
  constructor
  · intro h
    rw [h] at hadd
    omega
  · rintro ⟨h1, h2⟩
    omega

theorem hpDrain3Pct_eq_zero_iff (damage : Nat) :
    hpDrain3Pct damage = 0 ↔ damage < 34 := by
  rw [hpDrain3Pct_eq_iff]
  omega

theorem hpDrain3Pct_pos_iff (damage : Nat) :
    0 < hpDrain3Pct damage ↔ 34 ≤ damage := by
  by_cases h : damage < 34
  · have hz := (hpDrain3Pct_eq_zero_iff damage).mpr h
    rw [hz]
    have h34 : ¬ 34 ≤ damage := by omega
    simp [h34]
  · have h34 : 34 ≤ damage := by omega
    have h100 : 100 ≤ damage * 3 := by omega
    have h1 : 1 ≤ damage * 3 / 100 := by
      rw [Nat.le_div_iff_mul_le (by decide : 0 < 100)]
      omega
    unfold hpDrain3Pct
    omega

theorem hpDrain3Pct_mono {d1 d2 : Nat} (h : d1 ≤ d2) :
    hpDrain3Pct d1 ≤ hpDrain3Pct d2 := by
  unfold hpDrain3Pct
  exact Nat.div_le_div_right (Nat.mul_le_mul_right 3 h)

theorem hpDrain3Pct_lt {damage : Nat} (h : 0 < damage) :
    hpDrain3Pct damage < damage := by
  unfold hpDrain3Pct
  rw [Nat.div_lt_iff_lt_mul (by decide : 0 < 100)]
  omega

/-! ### Critical Anger general characterization -/

theorem criticalAngerAdd_eq_iff (weaponId hp : Nat) :
    criticalAngerAdd weaponId hp = 248 ↔ weaponId = 4681 ∧ 12 < hp := by
  unfold criticalAngerAdd
  by_cases h : weaponId = 4681 ∧ 12 < hp <;> simp [h]

theorem criticalAngerAdd_eq_zero_iff (weaponId hp : Nat) :
    criticalAngerAdd weaponId hp = 0 ↔ weaponId ≠ 4681 ∨ hp ≤ 12 := by
  unfold criticalAngerAdd
  by_cases h : weaponId = 4681 ∧ 12 < hp
  · rw [if_pos h]
    constructor
    · intro h0; exact absurd h0 (by decide)
    · intro hh; rcases hh with h1 | h2
      · exact absurd h.1 h1
      · omega
  · rw [if_neg h]
    constructor
    · intro _; by_cases hw : weaponId = 4681
      · right; omega
      · left; exact hw
    · intro _; rfl

theorem criticalAngerAdd_bounds (weaponId hp : Nat) :
    criticalAngerAdd weaponId hp = 0 ∨ criticalAngerAdd weaponId hp = 248 := by
  unfold criticalAngerAdd
  by_cases h : weaponId = 4681 ∧ 12 < hp <;> simp [h]

theorem criticalAngerCost_eq_iff (weaponId hp : Nat) :
    criticalAngerCost weaponId hp = 12 ↔ weaponId = 4681 ∧ 12 < hp := by
  unfold criticalAngerCost
  by_cases h : weaponId = 4681 ∧ 12 < hp <;> simp [h]

theorem criticalAngerCost_eq_zero_iff (weaponId hp : Nat) :
    criticalAngerCost weaponId hp = 0 ↔ weaponId ≠ 4681 ∨ hp ≤ 12 := by
  unfold criticalAngerCost
  by_cases h : weaponId = 4681 ∧ 12 < hp
  · rw [if_pos h]
    constructor
    · intro h0; exact absurd h0 (by decide)
    · intro hh; rcases hh with h1 | h2
      · exact absurd h.1 h1
      · omega
  · rw [if_neg h]
    constructor
    · intro _; by_cases hw : weaponId = 4681
      · right; omega
      · left; exact hw
    · intro _; rfl

theorem criticalAngerHpAfter_eq (weaponId hp : Nat) :
    criticalAngerHpAfter weaponId hp =
      (if weaponId = 4681 ∧ 12 < hp then hp - 12 else hp) := by
  unfold criticalAngerHpAfter criticalAngerCost
  by_cases h : weaponId = 4681 ∧ 12 < hp
  · rw [if_pos h]; simp [h]
  · rw [if_neg h]; simp [h]

theorem criticalAngerHpAfter_pos_iff (weaponId hp : Nat) :
    0 < criticalAngerHpAfter weaponId hp ↔ 0 < hp := by
  rw [criticalAngerHpAfter_eq]
  by_cases h : weaponId = 4681 ∧ 12 < hp
  · simp [h]; omega
  · simp [h]

/-! ### Branch of Mother Tree magic proc -/

theorem magicProcChance_eq_iff (weaponId : Nat) :
    magicProcChance weaponId = 30 ↔ weaponId = 5606 := by
  unfold magicProcChance
  by_cases h : weaponId = 5606 <;> simp [h]

theorem magicProcChance_eq_zero_iff (weaponId : Nat) :
    magicProcChance weaponId = 0 ↔ weaponId ≠ 5606 := by
  unfold magicProcChance
  by_cases h : weaponId = 5606 <;> simp [h]

theorem magicProcChance_bounds (weaponId : Nat) :
    magicProcChance weaponId = 0 ∨ magicProcChance weaponId = 30 := by
  unfold magicProcChance
  by_cases h : weaponId = 5606 <;> simp [h]

theorem magicProcChance_pos_iff (weaponId : Nat) :
    0 < magicProcChance weaponId ↔ weaponId = 5606 := by
  rw [← magicProcChance_eq_iff]
  have hb := magicProcChance_bounds weaponId
  rcases hb with h | h <;> rw [h] <;> decide

theorem magicProcExtra_mono_root {root1 root2 power mDef : Rat} (h : root1 ≤ root2)
    (hp : 0 ≤ power) (hm : 0 < mDef) :
    magicProcExtra root1 power mDef ≤ magicProcExtra root2 power mDef := by
  unfold magicProcExtra
  rw [Rat.div_def, Rat.div_def]
  have h1 : 91 * root1 ≤ 91 * root2 := Rat.mul_le_mul_of_nonneg_left h (by decide)
  have h2 : 91 * root1 * power ≤ 91 * root2 * power :=
    Rat.mul_le_mul_of_nonneg_right h1 hp
  exact Rat.mul_le_mul_of_nonneg_right h2 (Rat.le_of_lt (Rat.inv_pos.mpr hm))

/-! ### Shield selection and armor-set stat helpers -/

theorem shieldRequired_eq_of_condition (s : ArmorSet) (eq : List Nat)
    (h : s.shield ≠ 0 ∧ s.shield ∈ eq) : shieldRequired s eq = s.shield := by
  unfold shieldRequired; rw [if_pos h]

theorem shieldRequired_eq_zero_of_not (s : ArmorSet) (eq : List Nat)
    (h : ¬ (s.shield ≠ 0 ∧ s.shield ∈ eq)) : shieldRequired s eq = 0 := by
  unfold shieldRequired; rw [if_neg h]

theorem shieldRequired_eq_zero_iff (s : ArmorSet) (eq : List Nat) :
    shieldRequired s eq = 0 ↔ s.shield = 0 ∨ s.shield ∉ eq := by
  unfold shieldRequired
  by_cases h : s.shield ≠ 0 ∧ s.shield ∈ eq
  · rw [if_pos h]
    constructor
    · intro hz; exact absurd hz h.1
    · intro hh; rcases hh with hz | hnot
      · exact absurd hz h.1
      · exact absurd h.2 hnot
  · rw [if_neg h]
    constructor
    · intro _; by_cases hz : s.shield = 0
      · left; exact hz
      · right; intro hmem; exact h ⟨hz, hmem⟩
    · intro _; rfl

theorem shieldSkillSelected_eq_of_condition (s : ArmorSet) (eq : List Nat)
    (h : s.shield ≠ 0 ∧ s.shield ∈ eq) :
    shieldSkillSelected s eq = s.shieldSkillId := by
  unfold shieldSkillSelected; rw [if_pos h]

theorem shieldSkillSelected_eq_zero_iff (s : ArmorSet) (eq : List Nat) :
    shieldSkillSelected s eq = 0 ↔
      s.shield = 0 ∨ s.shield ∉ eq ∨ s.shieldSkillId = 0 := by
  unfold shieldSkillSelected
  by_cases h : s.shield ≠ 0 ∧ s.shield ∈ eq
  · rw [if_pos h]
    constructor
    · intro hz; right; right; exact hz
    · intro hh; rcases hh with hz | hnot | hsk
      · exact absurd hz h.1
      · exact absurd h.2 hnot
      · exact hsk
  · rw [if_neg h]
    constructor
    · intro _; by_cases hz : s.shield = 0
      · left; exact hz
      · right; left; intro hmem; exact h ⟨hz, hmem⟩
    · intro _; rfl

theorem reflectDamOfSet_eq_iff (skillId : Nat) :
    reflectDamOfSet skillId = 5 ↔ skillId = 3551 := by
  unfold reflectDamOfSet
  split <;> simp_all

theorem reflectDamOfSet_eq_zero_iff (skillId : Nat) :
    reflectDamOfSet skillId = 0 ↔ skillId ≠ 3551 := by
  unfold reflectDamOfSet
  split <;> simp_all

theorem reflectDamOfSet_bounds (skillId : Nat) :
    reflectDamOfSet skillId = 0 ∨ reflectDamOfSet skillId = 5 := by
  unfold reflectDamOfSet
  split <;> simp

theorem absorbDamOfSet_eq_iff (skillId : Nat) :
    absorbDamOfSet skillId = 3 ↔ skillId = 3538 := by
  unfold absorbDamOfSet
  split <;> simp_all

theorem absorbDamOfSet_eq_zero_iff (skillId : Nat) :
    absorbDamOfSet skillId = 0 ↔ skillId ≠ 3538 := by
  unfold absorbDamOfSet
  split <;> simp_all

theorem absorbDamOfSet_bounds (skillId : Nat) :
    absorbDamOfSet skillId = 0 ∨ absorbDamOfSet skillId = 3 := by
  unfold absorbDamOfSet
  split <;> simp

theorem setWeaponConditionalApplies_iff (weaponKind : String) :
    setWeaponConditionalApplies weaponKind = true ↔ weaponKind = "Weapon.Bow" := by
  unfold setWeaponConditionalApplies
  exact beq_iff_eq

theorem armorSets_names_distinct_bool :
    armorSets.all (fun t => armorSets.all (fun s => !(t.name == s.name) || (t == s))) = true := by
  decide

theorem armorSets_name_injective {s t : ArmorSet} (hs : s ∈ armorSets) (ht : t ∈ armorSets)
    (h : t.name = s.name) : t = s := by
  have hb := armorSets_names_distinct_bool
  rw [List.all_eq_true] at hb
  have h1 := hb t ht
  rw [List.all_eq_true] at h1
  have h2 := h1 s hs
  simp [h] at h2
  exact h2

theorem lookupSetByName_eq_some_iff (name : String) (s : ArmorSet) :
    lookupSetByName name = some s ↔ s ∈ armorSets ∧ s.name = name := by
  constructor
  · intro h
    have h' : armorSets.find? (fun x => x.name == name) = some s := h
    have hmem : s ∈ armorSets := List.mem_of_find?_eq_some h'
    have hp := List.find?_some h'
    exact ⟨hmem, beq_iff_eq.mp hp⟩
  · rintro ⟨hmem, hname⟩
    cases hlook : lookupSetByName name with
    | none =>
        have h' : armorSets.find? (fun x => x.name == name) = none := hlook
        have hnone := (List.find?_eq_none.mp h') s hmem
        have hbt : (s.name == name) = true := beq_iff_eq.mpr hname
        exact absurd hbt hnone
    | some t =>
        have h' : armorSets.find? (fun x => x.name == name) = some t := hlook
        have htmem : t ∈ armorSets := List.mem_of_find?_eq_some h'
        have hp := List.find?_some h'
        have htname : t.name = name := beq_iff_eq.mp hp
        have hts : t = s :=
          armorSets_name_injective (s := s) (t := t) hmem htmem (by rw [htname, hname])
        rw [hts]

theorem lookupSetByName_mem {name : String} {s : ArmorSet}
    (h : lookupSetByName name = some s) : s ∈ armorSets :=
  (lookupSetByName_eq_some_iff name s).mp h |>.1

theorem lookupSetByName_name {name : String} {s : ArmorSet}
    (h : lookupSetByName name = some s) : s.name = name :=
  (lookupSetByName_eq_some_iff name s).mp h |>.2

theorem lookupSetByName_eq_none_iff (name : String) :
    lookupSetByName name = none ↔ ∀ s ∈ armorSets, s.name ≠ name := by
  unfold lookupSetByName
  rw [List.find?_eq_none]
  constructor
  · intro h s hs hname
    have hb := h s hs
    exact hb (beq_iff_eq.mpr hname)
  · intro h s hs
    have hb : s.name ≠ name := h s hs
    rw [beq_false_of_ne hb]
    decide

end C4Spec.Proofs.WeaponSets
