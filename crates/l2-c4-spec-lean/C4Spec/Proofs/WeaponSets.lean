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

end C4Spec.Proofs.WeaponSets
