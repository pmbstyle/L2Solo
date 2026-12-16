import C4Spec.DeathPenalty

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.DeathPenalty

open C4Spec.DeathPenalty

theorem atLeastOne_pos (n : Nat) : 1 ≤ atLeastOne n := by
  unfold atLeastOne
  by_cases h : n = 0
  · simp [h]
  · simp [h]; omega

theorem atLeastOne_of_pos {n : Nat} (h : 0 < n) : atLeastOne n = n := by
  unfold atLeastOne
  have hne : n ≠ 0 := by omega
  simp [hne]

theorem atLeastOne_zero : atLeastOne 0 = 1 := by
  unfold atLeastOne
  simp

theorem deathExpLossBps_low {level : Nat} (h1 : 1 ≤ level) (h19 : level ≤ 19)
    (quarter : Bool) :
    deathExpLossBps level quarter = if quarter then 250 else 1000 := by
  unfold deathExpLossBps
  simp [h19]

theorem deathExpLossBps_mid {level : Nat} (h20 : 20 ≤ level) (h39 : level ≤ 39)
    (quarter : Bool) :
    deathExpLossBps level quarter = if quarter then 175 else 700 := by
  unfold deathExpLossBps
  have hnot : ¬ level ≤ 19 := by omega
  simp [hnot, h39]

theorem deathExpLossBps_high {level : Nat} (h40 : 40 ≤ level) (quarter : Bool) :
    deathExpLossBps level quarter = if quarter then 100 else 400 := by
  unfold deathExpLossBps
  have hnot1 : ¬ level ≤ 19 := by omega
  have hnot2 : ¬ level ≤ 39 := by omega
  simp [hnot1, hnot2]

theorem deathExpLossBps_quarter (level : Nat) :
    deathExpLossBps level true = deathExpLossBps level false / 4 := by
  unfold deathExpLossBps
  simp

theorem deathExpLossBps_bounds (level : Nat) (quarter : Bool) :
    100 ≤ deathExpLossBps level quarter ∧ deathExpLossBps level quarter ≤ 1000 := by
  unfold deathExpLossBps
  by_cases h19 : level ≤ 19
  · simp [h19]
    cases quarter <;> simp
  · by_cases h39 : level ≤ 39
    · simp [h19, h39]
      cases quarter <;> simp
    · simp [h19, h39]
      cases quarter <;> simp

theorem deathExpLossBps_pos (level : Nat) (quarter : Bool) :
    0 < deathExpLossBps level quarter :=
  by have h := (deathExpLossBps_bounds level quarter).1; omega

theorem deathExpLossBps_le_thousand (level : Nat) (quarter : Bool) :
    deathExpLossBps level quarter ≤ 1000 :=
  (deathExpLossBps_bounds level quarter).2

theorem deathExpLossRate_spec (interval bps : Nat) :
    20000 * deathExpLossRate interval bps ≤ 2 * interval * bps + 10000 ∧
      2 * interval * bps + 10000 <
        20000 * (deathExpLossRate interval bps + 1) := by
  unfold deathExpLossRate
  have hdiv := Nat.div_add_mod (2 * interval * bps + 10000) 20000
  have hmod := Nat.mod_lt (2 * interval * bps + 10000) (by omega : 0 < 20000)
  omega

theorem deathExpLossRate_le_interval {interval bps : Nat} (hbps : bps ≤ 10000) :
    deathExpLossRate interval bps ≤ interval := by
  unfold deathExpLossRate
  rw [Nat.div_le_iff_le_mul (by omega : 0 < 20000)]
  have hb : 2 * interval * bps ≤ 2 * interval * 10000 :=
    Nat.mul_le_mul_left (2 * interval) hbps
  omega

theorem deathExpLossRate_mono_interval {i₁ i₂ bps : Nat} (hi : i₁ ≤ i₂) :
    deathExpLossRate i₁ bps ≤ deathExpLossRate i₂ bps := by
  unfold deathExpLossRate
  apply Nat.div_le_div_right
  have h : 2 * i₁ * bps ≤ 2 * i₂ * bps :=
    Nat.mul_le_mul_right bps (Nat.mul_le_mul_left 2 hi)
  omega

theorem deathExpLossRate_mono_bps {interval b₁ b₂ : Nat} (hb : b₁ ≤ b₂) :
    deathExpLossRate interval b₁ ≤ deathExpLossRate interval b₂ := by
  unfold deathExpLossRate
  apply Nat.div_le_div_right
  have h : 2 * interval * b₁ ≤ 2 * interval * b₂ :=
    Nat.mul_le_mul_left (2 * interval) hb
  omega

theorem deathExpLoss_eq_some {interval bps : Nat} (hbps : bps ≤ 10000)
    (hint : interval ≤ maxDeathExpInterval) :
    deathExpLoss interval bps = some (deathExpLossRate interval bps) := by
  unfold deathExpLoss
  have hcond : ¬ (bps > 10000 ∨ interval > maxDeathExpInterval) := by omega
  rw [if_neg hcond]

theorem deathExpLoss_none_of_bps_gt {interval bps : Nat} (h : 10000 < bps) :
    deathExpLoss interval bps = none := by
  unfold deathExpLoss
  rw [if_pos (by omega)]

theorem deathExpLoss_none_of_interval_gt {interval bps : Nat}
    (h : maxDeathExpInterval < interval) :
    deathExpLoss interval bps = none := by
  unfold deathExpLoss
  rw [if_pos (by omega)]

theorem deathExpLoss_getD_le_interval {interval bps : Nat} (hbps : bps ≤ 10000) :
    (deathExpLoss interval bps).getD 0 ≤ interval := by
  unfold deathExpLoss
  by_cases hcond : bps > 10000 ∨ interval > maxDeathExpInterval
  · rw [if_pos hcond]
    simp
  · rw [if_neg hcond]
    simp
    exact deathExpLossRate_le_interval hbps

theorem hasLuckyProtection_true_iff (level : Nat) (knows : Bool) :
    hasLuckyProtection level knows = true ↔ level ≤ 4 ∧ knows = true := by
  unfold hasLuckyProtection
  rw [Bool.and_eq_true, decide_eq_true_eq]

theorem hasLuckyProtection_false_of_gt_four {level : Nat} (h : 4 < level)
    (knows : Bool) : hasLuckyProtection level knows = false := by
  unfold hasLuckyProtection
  have hnot : ¬ level ≤ 4 := by omega
  simp [hnot]

theorem quarterPenalty_iff (ctx : DeathPenaltyContext) :
    ctx.quarterPenalty = true ↔ ctx.clanWar = true ∨ ctx.festival = true := by
  unfold DeathPenaltyContext.quarterPenalty
  simp [Bool.or_eq_true]

theorem deathNoPenaltyReason_explicit (level : Nat) (ctx : DeathPenaltyContext)
    (h : ctx.explicitNoPenalty = true) (hreason : ctx.explicitReason = none) :
    deathNoPenaltyReason level ctx = some "explicit_no_penalty" := by
  unfold deathNoPenaltyReason explicitNoPenaltyReason
  simp [h, hreason]

theorem deathNoPenaltyReason_explicit_custom (level : Nat) (ctx : DeathPenaltyContext)
    (h : ctx.explicitNoPenalty = true) (r : String)
    (hreason : ctx.explicitReason = some r) (hr : r ≠ "") :
    deathNoPenaltyReason level ctx = some r := by
  unfold deathNoPenaltyReason explicitNoPenaltyReason
  simp [h, hreason, hr]

theorem deathNoPenaltyReason_explicit_empty (level : Nat) (ctx : DeathPenaltyContext)
    (h : ctx.explicitNoPenalty = true) (hreason : ctx.explicitReason = some "") :
    deathNoPenaltyReason level ctx = some "explicit_no_penalty" := by
  unfold deathNoPenaltyReason explicitNoPenaltyReason
  simp [h, hreason]

theorem deathNoPenaltyReason_arena (level : Nat) (ctx : DeathPenaltyContext)
    (hex : ctx.explicitNoPenalty = false) (h : ctx.arena = true) :
    deathNoPenaltyReason level ctx = some "arena" := by
  unfold deathNoPenaltyReason
  simp [hex, h]

theorem deathNoPenaltyReason_lucky_flag (level : Nat) (ctx : DeathPenaltyContext)
    (hex : ctx.explicitNoPenalty = false) (har : ctx.arena = false)
    (hev : ctx.event = false) (hdu : ctx.duel = false)
    (h : ctx.lucky = true) :
    deathNoPenaltyReason level ctx = some "lucky" := by
  unfold deathNoPenaltyReason
  simp [hex, har, hev, hdu, h]

theorem deathNoPenaltyReason_lucky_skill (level : Nat) (ctx : DeathPenaltyContext)
    (hex : ctx.explicitNoPenalty = false) (har : ctx.arena = false)
    (hev : ctx.event = false) (hdu : ctx.duel = false)
    (hlvl : level ≤ 4) (hskill : ctx.luckySkill = true) :
    deathNoPenaltyReason level ctx = some "lucky" := by
  unfold deathNoPenaltyReason
  have hp : hasLuckyProtection level ctx.luckySkill = true := by
    rw [hasLuckyProtection_true_iff]
    exact ⟨hlvl, hskill⟩
  simp [hex, har, hev, hdu, hp]

theorem deathNoPenaltyReason_pvp_zone (level : Nat) (ctx : DeathPenaltyContext)
    (hex : ctx.explicitNoPenalty = false) (har : ctx.arena = false)
    (hev : ctx.event = false) (hdu : ctx.duel = false)
    (hlucky : ctx.lucky = false)
    (hprot : hasLuckyProtection level ctx.luckySkill = false)
    (hpvp : ctx.pvpZone = true) (hkp : ctx.killerPlayable = true)
    (hsz : ctx.siegeZone = false) :
    deathNoPenaltyReason level ctx = some "pvp_zone" := by
  unfold deathNoPenaltyReason
  simp [hex, har, hev, hdu, hlucky, hprot, hpvp, hkp, hsz]

theorem deathNoPenaltyReason_siege (level : Nat) (ctx : DeathPenaltyContext)
    (hex : ctx.explicitNoPenalty = false) (har : ctx.arena = false)
    (hev : ctx.event = false) (hdu : ctx.duel = false)
    (hlucky : ctx.lucky = false)
    (hprot : hasLuckyProtection level ctx.luckySkill = false)
    (hsz : ctx.siegeZone = true) (hsp : ctx.siegeParticipant = true)
    (hkill : (ctx.killerPlayable || ctx.killerSiegeNpc) = true) :
    deathNoPenaltyReason level ctx = some "siege_participant" := by
  unfold deathNoPenaltyReason
  simp [hex, har, hev, hdu, hlucky, hprot, hsz, hsp, hkill]

theorem deathNoPenaltyReason_none_of_clear (level : Nat) (ctx : DeathPenaltyContext)
    (hex : ctx.explicitNoPenalty = false) (har : ctx.arena = false)
    (hev : ctx.event = false) (hdu : ctx.duel = false)
    (hlucky : ctx.lucky = false)
    (hprot : hasLuckyProtection level ctx.luckySkill = false)
    (hpvp : ctx.pvpZone = false) (hsz : ctx.siegeZone = false)
    (hsp : ctx.siegeParticipant = false)
    (hkp : ctx.killerPlayable = false)
    (hks : ctx.killerSiegeNpc = false) :
    deathNoPenaltyReason level ctx = none := by
  unfold deathNoPenaltyReason
  simp [hex, har, hev, hdu, hlucky, hprot, hpvp, hsz, hsp, hkp, hks]

theorem not_noDeathPenalty_of_clear (level : Nat) (ctx : DeathPenaltyContext)
    (hex : ctx.explicitNoPenalty = false) (har : ctx.arena = false)
    (hev : ctx.event = false) (hdu : ctx.duel = false)
    (hlucky : ctx.lucky = false)
    (hprot : hasLuckyProtection level ctx.luckySkill = false)
    (hpvp : ctx.pvpZone = false) (hsz : ctx.siegeZone = false)
    (hsp : ctx.siegeParticipant = false)
    (hkp : ctx.killerPlayable = false)
    (hks : ctx.killerSiegeNpc = false) :
    ¬ noDeathPenalty level ctx := by
  unfold noDeathPenalty
  rw [deathNoPenaltyReason_none_of_clear level ctx hex har hev hdu hlucky hprot
    hpvp hsz hsp hkp hks]
  simp

theorem deathLevelInterval_of_below_cap (thresholds : Nat → Nat)
    {level maxLevel : Nat} (h1 : 1 ≤ level) (hlt : level < maxLevel) :
    deathLevelInterval level maxLevel thresholds =
      thresholds level - thresholds (level - 1) := by
  unfold deathLevelInterval atLeastOne
  have hlne : level ≠ 0 := by omega
  have hcne : maxLevel ≠ 0 := by omega
  have hnot : ¬ maxLevel ≤ level := by omega
  simp [hlne, hcne, hnot]

theorem deathLevelInterval_at_isMaxLevel (thresholds : Nat → Nat)
    {level maxLevel : Nat} (hcap2 : 2 ≤ maxLevel)
    (hmax : isMaxLevel level maxLevel) :
    deathLevelInterval level maxLevel thresholds =
      thresholds (maxLevel - 1) - thresholds (maxLevel - 2) := by
  unfold isMaxLevel at hmax
  unfold deathLevelInterval atLeastOne
  have hlne : level ≠ 0 := by omega
  have hcne : maxLevel ≠ 0 := by omega
  have hnotlt : ¬ maxLevel < 2 := by omega
  simp [hlne, hcne, hmax, hnotlt]

theorem deathPenaltyLoss_eq_zero_of_noPenalty {expBefore level maxLevel : Nat}
    {thresholds : Nat → Nat} {ctx : DeathPenaltyContext}
    (h : noDeathPenalty level ctx) :
    deathPenaltyLoss expBefore level maxLevel thresholds ctx = 0 := by
  unfold noDeathPenalty at h
  unfold deathPenaltyLoss
  rw [if_pos h]

theorem deathPenaltyLoss_le_expBefore (expBefore level maxLevel : Nat)
    (thresholds : Nat → Nat) (ctx : DeathPenaltyContext) :
    deathPenaltyLoss expBefore level maxLevel thresholds ctx ≤ expBefore := by
  unfold deathPenaltyLoss
  split
  · exact Nat.zero_le _
  · exact Nat.min_le_left _ _

theorem deathPenaltyLoss_le_interval (expBefore level maxLevel : Nat)
    (thresholds : Nat → Nat) (ctx : DeathPenaltyContext) :
    deathPenaltyLoss expBefore level maxLevel thresholds ctx ≤
      deathLevelInterval level maxLevel thresholds := by
  unfold deathPenaltyLoss
  split
  · exact Nat.zero_le _
  · dsimp only
    have hbps : deathExpLossBps level ctx.quarterPenalty ≤ 10000 := by
      have h := deathExpLossBps_le_thousand level ctx.quarterPenalty
      omega
    have hget := deathExpLoss_getD_le_interval
      (interval := deathLevelInterval level maxLevel thresholds)
      (bps := deathExpLossBps level ctx.quarterPenalty) hbps
    exact Nat.le_trans (Nat.min_le_right _ _) hget

end C4Spec.Proofs.DeathPenalty
