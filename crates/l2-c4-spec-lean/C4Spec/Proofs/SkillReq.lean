import C4Spec.SkillReq

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.SkillReq

open C4Spec.SkillReq
open C4Spec.Requirements
open C4Spec.Rounding

/-! Clean-room proofs for the ordered active-cast requirements, weapon masks,
charge lifecycle, reagent consumption and createItem conversion. -/

/-! ### Weapon mask gating -/

theorem weaponMask_gating_known :
    computeWeaponMask .sword 7 false = 4 ∧
      computeWeaponMask .bow 7 false = 32 ∧
      computeWeaponMask .blunt 7 false = 8 ∧
      computeWeaponMask .blunt 14 false = 16384 ∧
      computeWeaponMask .sword 7 true = 1048580 ∧
      (4 &&& computeWeaponMask .sword 7 false) ≠ 0 ∧
      (4 &&& computeWeaponMask .bow 7 false) = 0 ∧
      (16384 &&& computeWeaponMask .blunt 14 false) ≠ 0 ∧
      (1048576 &&& computeWeaponMask .sword 7 true) ≠ 0 ∧
      (1048576 &&& computeWeaponMask .sword 7 false) = 0 := by
  decide

theorem weapons_allowed_zero_passes (s : CastState) :
    (0 &&& weaponMaskOf s) = 0 := by simp

/-! ### Ordered requirement checks -/

theorem requirements_pass (s : CastState) (hmo : s.mounted = false) :
    checkRequirements s {} = none := by
  unfold checkRequirements
  simp [hmo]

theorem hpCost_first (s : CastState) (r : CastReq)
    (h1 : 0 < r.hpCost) (hsummon : s.isSummon = true) (h2 : s.hp ≤ r.hpCost) :
    checkRequirements s r = some .hpCost := by
  unfold checkRequirements
  rw [if_pos ⟨h1, hsummon, h2⟩]

theorem items_precede_weapon (s : CastState) (r : CastReq)
    (hhp : r.hpCost = 0) (hmo : s.mounted = false) (hsu : r.summon = false)
    (hitem : r.genericReagent = true ∧ s.itemCount < r.itemCount)
    (hweapon : r.weaponsAllowed ≠ 0 ∧ (r.weaponsAllowed &&& weaponMaskOf s) = 0) :
    checkRequirements s r = some .items := by
  unfold checkRequirements
  have h1 : ¬ (0 < r.hpCost ∧ s.isSummon = true ∧ s.hp ≤ r.hpCost) := by simp [hhp]
  have h2 : ¬ (s.mounted = true ∧ r.spell = false ∧ s.skillId ≠ 325) := by simp [hmo]
  have h3 : ¬ (r.summon && !s.summonValid) = true := by simp [hsu]
  rw [if_neg h1, if_neg h2, if_neg h3]
  simp [hitem.1, hitem.2]

theorem mounted_nonspell_blocks (s : CastState) (r : CastReq)
    (hmo : s.mounted = true) (hsp : r.spell = false) (hid : s.skillId ≠ 325)
    (hhp : ¬ (0 < r.hpCost ∧ s.isSummon = true ∧ s.hp ≤ r.hpCost)) :
    checkRequirements s r = some .mounted := by
  unfold checkRequirements
  rw [if_neg hhp, if_pos ⟨hmo, hsp, hid⟩]

theorem requirements_known :
    checkRequirements {} {} = none ∧
      checkRequirements { hp := 100, isSummon := true } { hpCost := 100 } = some .hpCost ∧
      checkRequirements { hp := 50 } { hpCost := 100 } = none ∧
      checkRequirements { hp := 101, isSummon := true } { hpCost := 100 } = none ∧
      checkRequirements { hp := 500, mounted := true } {} = some .mounted ∧
      checkRequirements { hp := 500, mounted := true } { spell := true } = none ∧
      checkRequirements { hp := 500, mounted := true, skillId := 325 } {} = none ∧
      checkRequirements { hp := 500, mounted := true } { physicalSkill := true } = some .mounted ∧
      checkRequirements { hp := 500, mounted := true } { physicalSkill := true, spell := true } = none ∧
      checkRequirements { hp := 500, summonValid := false } { summon := true } = some .summon ∧
      checkRequirements { hp := 500, itemCount := 2 } { genericReagent := true, itemCount := 3 } = some .items ∧
      checkRequirements { hp := 500, materialCount := 0 } { createItemMaterial := true, materialCount := 1 } = some .material ∧
      checkRequirements { hp := 500, charges := 0 } { charges := 1 } = some .charges ∧
      checkRequirements { hp := 500, weaponKind := .bow } { weaponsAllowed := 4 } = some .weapon ∧
      checkRequirements { hp := 500, weaponKind := .sword, hasShield := false } { shield := true } = some .shield ∧
      checkRequirements { hp := 500, seated := true } { standing := true } = some .standing ∧
      checkRequirements { hp := 60, maxHp := 100 } { hpPercentAtMost := some 50 } = some (.hpPercent 50) ∧
      checkRequirements { hp := 50, maxHp := 100 } { hpPercentAtMost := some 50 } = none ∧
      checkRequirements { hp := 50, maxHp := 0 } { hpPercentAtMost := some 50 } = none ∧
      checkRequirements { hp := 500, clanLeader := false } { clanLeader := true } = some .clanLeader ∧
      checkRequirements { hp := 500, elementalSeeds := false } { elementalSeeds := true } = some .elementalSeeds ∧
      checkRequirements { hp := 500, isNight := false } { night := true } = some .night ∧
      checkRequirements { hp := 500, siegeAttacker := false } { siegeAttacker := true } = some .siegeAttacker ∧
      checkRequirements { hp := 500, itemCount := 0, weaponKind := .bow }
        { genericReagent := true, itemCount := 1, weaponsAllowed := 4 } = some .items := by
  decide

theorem failure_messages_known :
    failureMessage .items = some "Not enough required items." ∧
      failureMessage .material = some "Not enough required items." ∧
      failureMessage .charges = some "Not enough charges." ∧
      failureMessage .weapon = some "Incorrect weapon." ∧
      failureMessage .shield = some "A shield must be equipped." ∧
      failureMessage .standing = some "Cannot use while sitting." ∧
      failureMessage .hpCost = some "Not enough HP." ∧
      failureMessage .mounted = some "Physical skills cannot be used while riding a strider." ∧
      failureMessage (.hpPercent 50) = some "Can only be used when one's own remaining HP is 50% or less." ∧
      failureMessage .elementalSeeds = some "Proper elemental seeds required." ∧
      failureMessage .clanLeader = none ∧ failureMessage .night = none ∧
      failureMessage .siegeAttacker = none ∧ failureMessage .summon = none := by
  decide

theorem hpPercentMessage_known :
    hpPercentMessage 50 = "Can only be used when one's own remaining HP is 50% or less." ∧
      hpPercentMessage 20 = "Can only be used when one's own remaining HP is 20% or less." := by
  decide

theorem applyHpCost_known :
    applyHpCost 50 100 = 1 ∧ applyHpCost 2 1 = 1 ∧ applyHpCost 101 100 = 1 ∧
      applyHpCost 200 100 = 100 ∧ (applyHpCost 50 0) = 50 := by
  decide

/-! ### Charge lifecycle -/

theorem addCharge_known :
    addCharge 0 0 = 1 ∧ addCharge 3 5 = 4 ∧ addCharge 5 0 = 6 ∧ addCharge 5 5 = 5 := by
  decide

theorem addCharge_le_cap (current maxCharges : Nat) (h : 0 < maxCharges) :
    addCharge current maxCharges ≤ maxCharges := by
  unfold addCharge; simp [h]; omega

theorem addCharge_uncapped (current : Nat) : addCharge current 0 = current + 1 := by
  unfold addCharge; simp

theorem addCharge_increases (current maxCharges : Nat)
    (h : maxCharges = 0 ∨ current < maxCharges) :
    current < addCharge current maxCharges := by
  unfold addCharge
  by_cases hc : 0 < maxCharges
  · simp [hc]; omega
  · simp [hc]

theorem consumeCharge_known :
    consumeCharge 3 2 = { allowed := true, charges := 1 } ∧
      consumeCharge 1 2 = { allowed := false, charges := 1 } ∧
      consumeCharge 0 0 = { allowed := true, charges := 0 } := by
  decide

theorem consumeCharge_fail_preserves (current need : Nat) (h : current < need) :
    consumeCharge current need = { allowed := false, charges := current } := by
  unfold consumeCharge; simp [h]

theorem consumeCharge_conservation (current need : Nat) (h : need ≤ current) :
    (consumeCharge current need).allowed = true ∧
      (consumeCharge current need).charges = current - need ∧
      current = need + (consumeCharge current need).charges := by
  unfold consumeCharge
  have hnot : ¬ current < need := by omega
  simp [hnot]; omega

theorem charge_expire_clears (c : Nat) : expireCharges c = 0 := rfl

theorem charge_death_clears (c : Nat) : clearChargesOnDeath c = 0 := rfl

theorem charge_stack_uncapped_monotone (a b : Nat) (h : a ≤ b) :
    addCharge a 0 ≤ addCharge b 0 := by
  unfold addCharge; simp; omega

/-! ### Reagent consumption and createItem -/

theorem shouldConsumeSkillItems_known :
    shouldConsumeSkillItems "damage" = true ∧
      shouldConsumeSkillItems "effect" = true ∧
      shouldConsumeSkillItems "healPercent" = true ∧
      shouldConsumeSkillItems "siegeFlag" = true ∧
      shouldConsumeSkillItems "heal" = false ∧
      shouldConsumeSkillItems "healStatic" = false ∧
      shouldConsumeSkillItems "hot" = false := by
  decide

theorem reagentConsumed_known :
    reagentConsumed "damage" true 7 3 = 3 ∧
      reagentConsumed "damage" false 7 3 = 0 ∧
      reagentConsumed "heal" true 7 0 = 0 ∧
      reagentConsumed "healPercent" true 7 3 = 3 ∧
      reagentConsumed "damage" true 2 3 = 0 := by
  decide

theorem reagentConsumed_le_owned (t : String) (success : Bool) (owned required : Nat) :
    reagentConsumed t success owned required ≤ owned := by
  unfold reagentConsumed
  by_cases h : shouldConsumeSkillItems t = true ∧ success = true ∧ required ≤ owned
  · have hc : (shouldConsumeSkillItems t && success && decide (required ≤ owned)) = true := by
      simp [h.1, h.2.1, h.2.2]
    simp [hc]; exact h.2.2
  · have hc : ¬ (shouldConsumeSkillItems t && success && decide (required ≤ owned)) = true := by
      intro hh
      rw [Bool.and_eq_true_iff, Bool.and_eq_true_iff, decide_eq_true_eq] at hh
      exact h ⟨hh.1.1, hh.1.2, hh.2⟩
    simp [hc]

theorem reagentConsumed_zero_on_fail (t : String) (owned required : Nat) :
    reagentConsumed t false owned required = 0 := by
  unfold reagentConsumed; simp

theorem reagentConsumed_nonconsuming (t : String) (success : Bool) (owned required : Nat)
    (h : shouldConsumeSkillItems t = false) :
    reagentConsumed t success owned required = 0 := by
  unfold reagentConsumed; simp [h]

theorem createItem_known :
    createItemResult true 5 3 10 = { allowed := true, materialConsumed := 3, productsCreated := 10 } ∧
      createItemResult false 2 3 10 = { allowed := false, materialConsumed := 0, productsCreated := 0 } := by
  decide

theorem createItemResult_allowed_iff (success : Bool) (materialCount materialRequired productCount : Nat) :
    (createItemResult success materialCount materialRequired productCount).allowed = true ↔
      success = true ∧ materialRequired ≤ materialCount := by
  unfold createItemResult
  by_cases h : success = true ∧ materialRequired ≤ materialCount
  · have hc : (success && decide (materialRequired ≤ materialCount)) = true := by
      simp [h.1, h.2]
    rw [if_pos hc]
    simp [h.1, h.2]
  · have hc : ¬ (success && decide (materialRequired ≤ materialCount)) = true := by
      intro hh
      rw [Bool.and_eq_true_iff, decide_eq_true_eq] at hh
      exact h ⟨hh.1, hh.2⟩
    rw [if_neg hc]
    constructor
    · intro hh; exact False.elim (absurd hh (by decide))
    · intro hh; exact False.elim (h hh)

theorem createItemResult_conservation (success : Bool) (materialCount materialRequired productCount : Nat) :
    (createItemResult success materialCount materialRequired productCount).allowed = true →
      (createItemResult success materialCount materialRequired productCount).materialConsumed = materialRequired ∧
        (createItemResult success materialCount materialRequired productCount).productsCreated = productCount := by
  intro h
  unfold createItemResult at h ⊢
  by_cases hc : (success && decide (materialRequired ≤ materialCount)) = true
  · simp [hc]
  · simp [hc] at h

end C4Spec.Proofs.SkillReq
