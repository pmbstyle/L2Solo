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

theorem deathHalfBps_bounds (level : Nat) :
    800 ≤ deathHalfBps level ∧ deathHalfBps level ≤ 2000 := by
  unfold deathHalfBps
  dsimp only
  have hp := atLeastOne_pos level
  by_cases h : 2000 - 25 * (atLeastOne level - 1) ≤ 800
  · rw [if_pos h]; constructor <;> omega
  · rw [if_neg h]; constructor <;> omega

theorem deathHalfBps_known :
    deathHalfBps 1 = 2000 ∧ deathHalfBps 2 = 1975 ∧ deathHalfBps 3 = 1950 ∧
      deathHalfBps 40 = 1025 ∧ deathHalfBps 41 = 1000 ∧ deathHalfBps 48 = 825 ∧
      deathHalfBps 49 = 800 ∧ deathHalfBps 50 = 800 := by decide

theorem deathHalfBps_floor {level : Nat} (h : 49 ≤ level) :
    deathHalfBps level = 800 := by
  unfold deathHalfBps
  have hp : atLeastOne level = level := atLeastOne_of_pos (by omega)
  have hle : 2000 - 25 * (atLeastOne level - 1) ≤ 800 := by omega
  simp [hle]

theorem deathHalfBps_pos (level : Nat) : 0 < deathHalfBps level :=
  by have h := (deathHalfBps_bounds level).1; omega

theorem deathHalfBps_le_two_thousand (level : Nat) : deathHalfBps level ≤ 2000 :=
  (deathHalfBps_bounds level).2

theorem deathBps_known :
    deathBps 1 = 1000 ∧ deathBps 2 = 1975 / 2 ∧ deathBps 41 = 500 ∧
      deathBps 49 = 400 ∧ deathBps 50 = 400 := by
  unfold deathBps deathHalfBps atLeastOne; grind

theorem deathPercent_known :
    deathPercent 1 = 10 ∧ deathPercent 2 = 79 / 8 ∧ deathPercent 41 = 5 ∧
      deathPercent 49 = 4 ∧ deathPercent 50 = 4 := by
  unfold deathPercent deathHalfBps atLeastOne; grind

theorem deathQuarterBps_known :
    deathQuarterBps 1 = 250 ∧ deathQuarterBps 2 = 1975 / 8 ∧
      deathQuarterBps 41 = 125 ∧ deathQuarterBps 49 = 100 ∧
      deathQuarterBps 50 = 100 := by
  unfold deathQuarterBps deathHalfBps atLeastOne; grind

theorem deathQuarterPercent_known :
    deathQuarterPercent 1 = 5 / 2 ∧ deathQuarterPercent 2 = 79 / 32 ∧
      deathQuarterPercent 41 = 5 / 4 ∧ deathQuarterPercent 49 = 1 ∧
      deathQuarterPercent 50 = 1 := by
  unfold deathQuarterPercent deathHalfBps atLeastOne; grind

theorem deathExpLossRate_spec (interval halfBps : Nat) (quarter : Bool) :
    (if quarter then 80000 else 20000) * deathExpLossRate interval halfBps quarter ≤ interval * halfBps ∧
      interval * halfBps <
        (if quarter then 80000 else 20000) * (deathExpLossRate interval halfBps quarter + 1) := by
  unfold deathExpLossRate
  let d := if quarter then 80000 else 20000
  let n := interval * halfBps
  have hd : 0 < d := by dsimp [d]; split <;> omega
  have hdm : d * (n / d) + n % d = n := Nat.div_add_mod n d
  have hmod : n % d < d := Nat.mod_lt n hd
  have hmul2 : d * (n / d + 1) = d * (n / d) + d := by rw [Nat.mul_add, Nat.mul_one]
  dsimp [d, n] at *
  constructor
  · omega
  · rw [hmul2]; omega

theorem deathExpLossRate_le_interval {interval halfBps : Nat} (hhb : halfBps ≤ 20000)
    (quarter : Bool) :
    deathExpLossRate interval halfBps quarter ≤ interval := by
  unfold deathExpLossRate
  cases quarter <;> simp
  · rw [Nat.div_le_iff_le_mul (by omega : 0 < 20000)]
    have h : interval * halfBps ≤ interval * 20000 := Nat.mul_le_mul_left interval hhb
    omega
  · rw [Nat.div_le_iff_le_mul (by omega : 0 < 80000)]
    have h : interval * halfBps ≤ interval * 20000 := Nat.mul_le_mul_left interval hhb
    omega

theorem deathExpLossRate_mono_interval {i₁ i₂ halfBps : Nat} (hi : i₁ ≤ i₂)
    (quarter : Bool) :
    deathExpLossRate i₁ halfBps quarter ≤ deathExpLossRate i₂ halfBps quarter := by
  unfold deathExpLossRate
  apply Nat.div_le_div_right
  exact Nat.mul_le_mul_right halfBps hi

theorem deathExpLossRate_mono_halfBps {interval h₁ h₂ : Nat} (hh : h₁ ≤ h₂)
    (quarter : Bool) :
    deathExpLossRate interval h₁ quarter ≤ deathExpLossRate interval h₂ quarter := by
  unfold deathExpLossRate
  apply Nat.div_le_div_right
  exact Nat.mul_le_mul_left interval hh

theorem deathExpLoss_eq_some {interval halfBps : Nat} (hhb : halfBps ≤ 2000)
    (hint : interval ≤ maxDeathExpInterval) (quarter : Bool) :
    deathExpLoss interval halfBps quarter =
      some (deathExpLossRate interval halfBps quarter) := by
  unfold deathExpLoss
  have hcond : ¬ (halfBps > maxDeathHalfBps ∨ interval > maxDeathExpInterval) := by
    unfold maxDeathHalfBps; omega
  rw [if_neg hcond]

theorem deathExpLoss_none_of_halfBps_gt {interval halfBps : Nat} (h : 2000 < halfBps)
    (quarter : Bool) :
    deathExpLoss interval halfBps quarter = none := by
  unfold deathExpLoss maxDeathHalfBps
  rw [if_pos (by omega)]

theorem deathExpLoss_none_of_interval_gt {interval halfBps : Nat}
    (h : maxDeathExpInterval < interval) (quarter : Bool) :
    deathExpLoss interval halfBps quarter = none := by
  unfold deathExpLoss
  rw [if_pos (by omega)]

theorem deathExpLoss_getD_le_interval {interval halfBps : Nat} (hhb : halfBps ≤ 20000)
    (quarter : Bool) :
    (deathExpLoss interval halfBps quarter).getD 0 ≤ interval := by
  unfold deathExpLoss maxDeathHalfBps
  by_cases hcond : halfBps > 2000 ∨ interval > maxDeathExpInterval
  · rw [if_pos hcond]
    simp
  · rw [if_neg hcond]
    simp
    exact deathExpLossRate_le_interval hhb quarter

theorem hasLuckyProtection_true_iff (level : Nat) (knows : Bool) :
    hasLuckyProtection level knows = true ↔ level < 5 ∧ knows = true := by
  unfold hasLuckyProtection
  rw [Bool.and_eq_true, decide_eq_true_eq]

theorem hasLuckyProtection_false_of_gt_four {level : Nat} (h : 4 < level)
    (knows : Bool) : hasLuckyProtection level knows = false := by
  unfold hasLuckyProtection
  have hnot : ¬ level < 5 := by omega
  simp [hnot]

theorem quarterPenalty_iff (ctx : DeathPenaltyContext) :
    ctx.quarterPenalty = true ↔ ctx.clanWar = true ∨ ctx.festival = true := by
  unfold DeathPenaltyContext.quarterPenalty
  simp [Bool.or_eq_true]

theorem peaceZero_iff (ctx : DeathPenaltyContext) :
    ctx.peaceZero = true ↔ ctx.clanWar = true ∧ ctx.peaceCell = true := by
  unfold DeathPenaltyContext.peaceZero
  simp [Bool.and_eq_true]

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

theorem deathNoPenaltyReason_event (level : Nat) (ctx : DeathPenaltyContext)
    (hexp : ctx.explicitNoPenalty = false) (hare : ctx.arena = false)
    (hev : ctx.event = true) :
    deathNoPenaltyReason level ctx = some "event" := by
  unfold deathNoPenaltyReason; simp [hexp, hare, hev]

theorem deathNoPenaltyReason_dontDecexp (level : Nat) (ctx : DeathPenaltyContext)
    (hexp : ctx.explicitNoPenalty = false) (hare : ctx.arena = false)
    (hev : ctx.event = false) (hd : ctx.dontDecexp = true) :
    deathNoPenaltyReason level ctx = some "dont_decexp" := by
  unfold deathNoPenaltyReason; simp [hexp, hare, hev, hd]

theorem deathNoPenaltyReason_dontDecexp_over_duel (level : Nat) (ctx : DeathPenaltyContext)
    (hexp : ctx.explicitNoPenalty = false) (hare : ctx.arena = false)
    (hev : ctx.event = false) (hd : ctx.dontDecexp = true) (hdu : ctx.duel = true) :
    deathNoPenaltyReason level ctx = some "dont_decexp" := by
  unfold deathNoPenaltyReason; simp [hexp, hare, hev, hd]

theorem deathNoPenaltyReason_duel (level : Nat) (ctx : DeathPenaltyContext)
    (hexp : ctx.explicitNoPenalty = false) (hare : ctx.arena = false)
    (hev : ctx.event = false) (hd : ctx.dontDecexp = false) (hdu : ctx.duel = true) :
    deathNoPenaltyReason level ctx = some "duel" := by
  unfold deathNoPenaltyReason; simp [hexp, hare, hev, hd, hdu]

theorem deathNoPenaltyReason_event_priority (level : Nat) (ctx : DeathPenaltyContext)
    (hexp : ctx.explicitNoPenalty = false) (hare : ctx.arena = false)
    (hev : ctx.event = true) (hd : ctx.dontDecexp = true) (hdu : ctx.duel = true) :
    deathNoPenaltyReason level ctx = some "event" := by
  unfold deathNoPenaltyReason; simp [hexp, hare, hev]

theorem deathNoPenaltyReason_lucky_flag (level : Nat) (ctx : DeathPenaltyContext)
    (hex : ctx.explicitNoPenalty = false) (har : ctx.arena = false)
    (hev : ctx.event = false) (hdont : ctx.dontDecexp = false) (hdu : ctx.duel = false)
    (h : ctx.lucky = true) :
    deathNoPenaltyReason level ctx = some "lucky" := by
  unfold deathNoPenaltyReason
  simp [hex, har, hev, hdont, hdu, h]

theorem deathNoPenaltyReason_lucky_skill (level : Nat) (ctx : DeathPenaltyContext)
    (hex : ctx.explicitNoPenalty = false) (har : ctx.arena = false)
    (hev : ctx.event = false) (hdont : ctx.dontDecexp = false) (hdu : ctx.duel = false)
    (hlvl : level < 5) (hskill : ctx.luckySkill = true) :
    deathNoPenaltyReason level ctx = some "lucky" := by
  unfold deathNoPenaltyReason
  have hp : hasLuckyProtection level ctx.luckySkill = true := by
    rw [hasLuckyProtection_true_iff]
    exact ⟨hlvl, hskill⟩
  simp [hex, har, hev, hdont, hdu, hp]

theorem deathNoPenaltyReason_pvp_zone (level : Nat) (ctx : DeathPenaltyContext)
    (hex : ctx.explicitNoPenalty = false) (har : ctx.arena = false)
    (hev : ctx.event = false) (hdont : ctx.dontDecexp = false) (hdu : ctx.duel = false)
    (hlucky : ctx.lucky = false)
    (hprot : hasLuckyProtection level ctx.luckySkill = false)
    (hpvp : ctx.pvpZone = true) (hkp : ctx.killerPlayable = true)
    (hsz : ctx.siegeZone = false) :
    deathNoPenaltyReason level ctx = some "pvp_zone" := by
  unfold deathNoPenaltyReason
  simp [hex, har, hev, hdont, hdu, hlucky, hprot, hpvp, hkp, hsz]

theorem deathNoPenaltyReason_siege (level : Nat) (ctx : DeathPenaltyContext)
    (hex : ctx.explicitNoPenalty = false) (har : ctx.arena = false)
    (hev : ctx.event = false) (hdont : ctx.dontDecexp = false) (hdu : ctx.duel = false)
    (hlucky : ctx.lucky = false)
    (hprot : hasLuckyProtection level ctx.luckySkill = false)
    (hsz : ctx.siegeZone = true) (hsp : ctx.siegeParticipant = true)
    (hkill : (ctx.killerPlayable || ctx.killerSiegeNpc) = true) :
    deathNoPenaltyReason level ctx = some "siege_participant" := by
  unfold deathNoPenaltyReason
  simp [hex, har, hev, hdont, hdu, hlucky, hprot, hsz, hsp, hkill]

theorem deathNoPenaltyReason_none_of_clear (level : Nat) (ctx : DeathPenaltyContext)
    (hex : ctx.explicitNoPenalty = false) (har : ctx.arena = false)
    (hev : ctx.event = false) (hdont : ctx.dontDecexp = false) (hdu : ctx.duel = false)
    (hlucky : ctx.lucky = false)
    (hprot : hasLuckyProtection level ctx.luckySkill = false)
    (hpvp : ctx.pvpZone = false) (hsz : ctx.siegeZone = false)
    (hsp : ctx.siegeParticipant = false)
    (hkp : ctx.killerPlayable = false)
    (hks : ctx.killerSiegeNpc = false) :
    deathNoPenaltyReason level ctx = none := by
  unfold deathNoPenaltyReason
  simp [hex, har, hev, hdont, hdu, hlucky, hprot, hpvp, hsz, hsp, hkp, hks]

theorem not_noDeathPenalty_of_clear (level : Nat) (ctx : DeathPenaltyContext)
    (hex : ctx.explicitNoPenalty = false) (har : ctx.arena = false)
    (hev : ctx.event = false) (hdont : ctx.dontDecexp = false) (hdu : ctx.duel = false)
    (hlucky : ctx.lucky = false)
    (hprot : hasLuckyProtection level ctx.luckySkill = false)
    (hpvp : ctx.pvpZone = false) (hsz : ctx.siegeZone = false)
    (hsp : ctx.siegeParticipant = false)
    (hkp : ctx.killerPlayable = false)
    (hks : ctx.killerSiegeNpc = false) :
    ¬ noDeathPenalty level ctx := by
  unfold noDeathPenalty
  rw [deathNoPenaltyReason_none_of_clear level ctx hex har hev hdont hdu hlucky hprot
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
    (thresholds : Nat → Nat) (ctx : DeathPenaltyContext)
    (hzone : ctx.specialZone = false) :
    deathPenaltyLoss expBefore level maxLevel thresholds ctx ≤
      deathLevelInterval level maxLevel thresholds := by
  unfold deathPenaltyLoss
  split
  · exact Nat.zero_le _
  · dsimp only
    have hhb := (deathHalfBps_bounds level).2
    rw [if_neg (by simp [hzone])]
    by_cases hp : ctx.peaceZero = true
    · rw [if_pos hp]; simp
    · rw [if_neg hp]
      by_cases hq : ctx.quarterPenalty = true
      · rw [if_pos hq]
        have hdiv : (deathLevelInterval level maxLevel thresholds * deathHalfBps level) / 80000 ≤
            deathLevelInterval level maxLevel thresholds := by
          have hb80000 : deathHalfBps level ≤ 80000 :=
            Nat.le_trans hhb (by decide : 2000 ≤ 80000)
          have hle : deathLevelInterval level maxLevel thresholds * deathHalfBps level ≤
              80000 * deathLevelInterval level maxLevel thresholds := by
            rw [Nat.mul_comm 80000 (deathLevelInterval level maxLevel thresholds)]
            exact Nat.mul_le_mul_left (deathLevelInterval level maxLevel thresholds) hb80000
          exact Nat.div_le_of_le_mul hle
        exact Nat.le_trans (Nat.min_le_right _ _) hdiv
      · rw [if_neg hq]
        have hdiv : (deathLevelInterval level maxLevel thresholds * deathHalfBps level) / 20000 ≤
            deathLevelInterval level maxLevel thresholds := by
          have hb20000 : deathHalfBps level ≤ 20000 :=
            Nat.le_trans hhb (by decide : 2000 ≤ 20000)
          have hle : deathLevelInterval level maxLevel thresholds * deathHalfBps level ≤
              20000 * deathLevelInterval level maxLevel thresholds := by
            rw [Nat.mul_comm 20000 (deathLevelInterval level maxLevel thresholds)]
            exact Nat.mul_le_mul_left (deathLevelInterval level maxLevel thresholds) hb20000
          exact Nat.div_le_of_le_mul hle
        exact Nat.le_trans (Nat.min_le_right _ _) hdiv

theorem deathPenaltyLoss_normal_known :
    deathPenaltyLoss 5000 50 78 (fun n => 1000 * n) {} = 40 ∧
      deathPenaltyLoss 5000 2 78 (fun n => 1000 * n) {} = 98 ∧
      deathPenaltyLoss 5000 4 78 (fun n => 1000 * n) {} = 96 := by decide

theorem deathPenaltyLoss_quarter_known :
    deathPenaltyLoss 5000 50 78 (fun n => 1000 * n) { clanWar := true } = 10 ∧
      deathPenaltyLoss 5000 2 78 (fun n => 1000 * n) { clanWar := true } = 24 ∧
      deathPenaltyLoss 5000 4 78 (fun n => 1000 * n) { festival := true } = 24 := by
  decide

theorem deathPenaltyLoss_peace_gated_known :
    deathPenaltyLoss 5000 50 78 (fun n => 1000 * n) { clanWar := true, peaceCell := true } = 0 ∧
      deathPenaltyLoss 5000 50 78 (fun n => 1000 * n) { peaceCell := true } = 40 ∧
      deathPenaltyLoss 5000 50 78 (fun n => 1000 * n) { festival := true, peaceCell := true } = 10 := by
  decide

theorem floorMag_cast (n : Nat) : floorMag (n : Rat) = n := by
  unfold floorMag
  rw [← Rat.intCast_natCast n, Rat.floor_intCast]
  rfl

theorem deathPenaltyLoss_special_zone_known :
    deathPenaltyLoss 5000 50 78 (fun n => 1000 * n)
        { specialZone := true, zoneMultiplier := (3 : Rat) / 2 } = 60 ∧
      deathPenaltyLoss 5000 50 78 (fun n => 1000 * n)
        { specialZone := true, zoneMultiplier := (1 : Rat) / 2, clanWar := true } = 20 := by
  constructor
  · unfold deathPenaltyLoss
    have hnr : deathNoPenaltyReason 50
        { specialZone := true, zoneMultiplier := (3 : Rat) / 2 } = none := by decide
    rw [if_neg (by simp [hnr])]
    show Nat.min 5000 (floorMag ((deathLevelInterval 50 78 (fun n => 1000 * n) : Rat) *
      (deathHalfBps 50 : Rat) * ((3 : Rat) / 2) / 20000)) = 60
    have hdl : deathLevelInterval 50 78 (fun n => 1000 * n) = 1000 := by decide
    have hhb : deathHalfBps 50 = 800 := by decide
    have hrat : ((1000 : Nat) : Rat) * ((800 : Nat) : Rat) * ((3 : Rat) / 2) / 20000 =
        ((60 : Nat) : Rat) := by grind
    rw [hdl, hhb, hrat, floorMag_cast]
    decide
  · unfold deathPenaltyLoss
    have hnr : deathNoPenaltyReason 50
        { specialZone := true, zoneMultiplier := (1 : Rat) / 2, clanWar := true } = none := by decide
    rw [if_neg (by simp [hnr])]
    show Nat.min 5000 (floorMag ((deathLevelInterval 50 78 (fun n => 1000 * n) : Rat) *
      (deathHalfBps 50 : Rat) * ((1 : Rat) / 2) / 20000)) = 20
    have hdl : deathLevelInterval 50 78 (fun n => 1000 * n) = 1000 := by decide
    have hhb : deathHalfBps 50 = 800 := by decide
    have hrat : ((1000 : Nat) : Rat) * ((800 : Nat) : Rat) * ((1 : Rat) / 2) / 20000 =
        ((20 : Nat) : Rat) := by grind
    rw [hdl, hhb, hrat, floorMag_cast]
    decide

-- ## Death penalty context derivation (`death.penalty_context_derivation`)

theorem derive_killerPlayable_eq (i : DeathContextInputs) :
    (deriveDeathPenaltyContext i).context.killerPlayable = i.source.killerPlayable := rfl

theorem derive_killerSiegeNpc_eq (i : DeathContextInputs) :
    (deriveDeathPenaltyContext i).context.killerSiegeNpc =
      (i.source.killerSiegeNpc || i.explicitKillerSiegeNpc) := rfl

theorem derive_clanWar_eq (i : DeathContextInputs) :
    (deriveDeathPenaltyContext i).context.clanWar =
      (i.explicitClanWar || i.victimFlags ||
        (i.source.killerPlayable && (i.realEnemy ||
          (decide (0 < i.victimClanId) && decide (0 < i.killerClanId) &&
            (i.clanWarOutgoing || i.clanWarIncoming))))) := rfl

theorem derive_dontDecexp_eq (i : DeathContextInputs) :
    (deriveDeathPenaltyContext i).context.dontDecexp = i.dontDecexp := rfl

theorem derive_peaceCell_eq (i : DeathContextInputs) :
    (deriveDeathPenaltyContext i).context.peaceCell = i.peaceCell := rfl

theorem derive_specialZone_eq (i : DeathContextInputs) :
    (deriveDeathPenaltyContext i).context.specialZone = i.specialZone := rfl

theorem derive_zoneMultiplier_eq (i : DeathContextInputs) :
    (deriveDeathPenaltyContext i).context.zoneMultiplier = i.zoneMultiplier := rfl

theorem derive_siegeZone_eq (i : DeathContextInputs) :
    (deriveDeathPenaltyContext i).context.siegeZone =
      (i.activeSiegeParticipant || i.explicitSiegeZone) := rfl

theorem derive_siegeParticipant_eq (i : DeathContextInputs) :
    (deriveDeathPenaltyContext i).context.siegeParticipant =
      (i.activeSiegeParticipant || i.explicitSiegeParticipant) := rfl

theorem derive_pkDropSuppressed_eq (i : DeathContextInputs) :
    (deriveDeathPenaltyContext i).pkDropSuppressed =
      (i.activeSiegeParticipant || i.arena) := rfl

/-- The explicit custom reason is dropped unless the explicit no-penalty flag
is set (the context leaves it as `none`). -/
theorem derive_explicitReason_eq (i : DeathContextInputs) :
    (deriveDeathPenaltyContext i).context.explicitReason =
      (if i.explicitNoPenalty then i.explicitReason else none) := rfl

/-- Source classification: only a playable character or an owner-resolved
summon/pet is a playable killer. -/
theorem derive_source_iff (i : DeathContextInputs) :
    (deriveDeathPenaltyContext i).context.killerPlayable = true ↔
      i.source = .playable ∨ i.source = .ownedSummon := by
  cases hs : i.source <;>
    simp [hs, deriveDeathPenaltyContext, DeathSourceKind.killerPlayable]

/-- A siege guard source sets `killerSiegeNpc`; NPC/self/none sources do not
unless the explicit override is set. -/
theorem derive_siegeNpc_iff (i : DeathContextInputs) :
    (deriveDeathPenaltyContext i).context.killerSiegeNpc = true ↔
      i.source = .siegeGuard ∨ i.explicitKillerSiegeNpc = true := by
  cases hs : i.source <;>
    simp [hs, deriveDeathPenaltyContext, DeathSourceKind.killerSiegeNpc]

/-- Enemy/war relation quarters the penalty: explicit override, victim flags,
or a playable killer with real-enemy relation or either active war direction
when both clans are present. -/
theorem derive_clanWar_iff (i : DeathContextInputs) :
    (deriveDeathPenaltyContext i).context.clanWar = true ↔
      i.explicitClanWar = true ∨ i.victimFlags = true ∨
        ((i.source = .playable ∨ i.source = .ownedSummon) ∧
          (i.realEnemy = true ∨
            (0 < i.victimClanId ∧ 0 < i.killerClanId ∧
              (i.clanWarOutgoing = true ∨ i.clanWarIncoming = true)))) := by
  cases hs : i.source <;>
    simp [hs, deriveDeathPenaltyContext, DeathSourceKind.killerPlayable,
      Bool.and_eq_true, decide_eq_true_eq, or_assoc, and_assoc] <;>
    grind

-- Named context inputs mirroring the oracle-vector cases.
def ctxEmpty : DeathContextInputs := {}
def ctxCustomReason : DeathContextInputs :=
  { explicitNoPenalty := true, explicitReason := some "arena_custom" }
def ctxNoPenaltyOnly : DeathContextInputs := { explicitNoPenalty := true }
def ctxReasonOnly : DeathContextInputs := { explicitReason := some "arena_custom" }
def ctxPlayer : DeathContextInputs := { source := .playable }
def ctxSummon : DeathContextInputs := { source := .ownedSummon }
def ctxNpc : DeathContextInputs := { source := .npc }
def ctxSelf : DeathContextInputs := { source := .selfSource }
def ctxSiegeGuard : DeathContextInputs := { source := .siegeGuard, activeSiegeParticipant := true }
def ctxActiveSiege : DeathContextInputs := { activeSiegeParticipant := true }
def ctxArena : DeathContextInputs := { arena := true }
def ctxDuel : DeathContextInputs := { explicitDuel := true }
def ctxPvpPlayer : DeathContextInputs := { source := .playable, pvpZone := true }
def ctxOutgoingWar : DeathContextInputs :=
  { source := .playable, victimClanId := 100, killerClanId := 200, clanWarOutgoing := true }
def ctxIncomingWar : DeathContextInputs :=
  { source := .playable, victimClanId := 100, killerClanId := 200, clanWarIncoming := true }
def ctxRealEnemy : DeathContextInputs :=
  { source := .playable, realEnemy := true }
def ctxVictimFlags : DeathContextInputs :=
  { victimFlags := true }
def ctxEnemyPeace : DeathContextInputs :=
  { source := .playable, victimClanId := 100, killerClanId := 200,
    clanWarOutgoing := true, peaceCell := true }
def ctxDontDecexp : DeathContextInputs := { dontDecexp := true }
def ctxSpecialZone : DeathContextInputs :=
  { specialZone := true, zoneMultiplier := (3 : Rat) / 2 }
def ctxNoVictimClan : DeathContextInputs :=
  { source := .playable, victimClanId := 0, killerClanId := 200, clanWarOutgoing := true }
def ctxNpcWar : DeathContextInputs :=
  { source := .npc, victimClanId := 100, killerClanId := 200, clanWarOutgoing := true }
def ctxSummonWar : DeathContextInputs :=
  { source := .ownedSummon, victimClanId := 100, killerClanId := 200, clanWarOutgoing := true }
def ctxExplicitSiegeNpc : DeathContextInputs :=
  { source := .npc, explicitSiegeZone := true, explicitSiegeParticipant := true,
    explicitKillerSiegeNpc := true }
def ctxExplicitSiegeParticipant : DeathContextInputs :=
  { explicitSiegeParticipant := true }
def ctxWarFestival : DeathContextInputs :=
  { festival := true, explicitClanWar := true }
def ctxExplicitNoPenalty : DeathContextInputs :=
  { explicitNoPenalty := true, explicitReason := some "war_holiday",
    festival := true, explicitClanWar := true }

/-- An explicit no-penalty flag with a custom reason reaches the context; an
explicit reason without the flag is discarded. -/
theorem derive_explicitReason_known :
    (deriveDeathPenaltyContext ctxCustomReason).context.explicitReason = some "arena_custom" ∧
    (deriveDeathPenaltyContext ctxNoPenaltyOnly).context.explicitReason = none ∧
    (deriveDeathPenaltyContext ctxReasonOnly).context.explicitReason = none := by
  decide

/-- Known-value matrix of the context derivation (from the oracle vectors):
source resolution, siege participation, arena/duel/event/PvP-zone flags, enemy/
war relation (either direction, real enemy, victim flags), dontDecexp, special
zone, gated peace cell and PK-drop suppression. -/
theorem deriveDeathPenaltyContext_known_values :
    (deriveDeathPenaltyContext ctxEmpty).context.killerPlayable = false ∧
    (deriveDeathPenaltyContext ctxEmpty).context.killerSiegeNpc = false ∧
    (deriveDeathPenaltyContext ctxEmpty).context.clanWar = false ∧
    (deriveDeathPenaltyContext ctxEmpty).pkDropSuppressed = false ∧
    (deriveDeathPenaltyContext ctxPlayer).context.killerPlayable = true ∧
    (deriveDeathPenaltyContext ctxSummon).context.killerPlayable = true ∧
    (deriveDeathPenaltyContext ctxNpc).context.killerPlayable = false ∧
    (deriveDeathPenaltyContext ctxSelf).context.killerPlayable = false ∧
    (deriveDeathPenaltyContext ctxSiegeGuard).context.killerSiegeNpc = true ∧
    (deriveDeathPenaltyContext ctxActiveSiege).context.siegeZone = true ∧
    (deriveDeathPenaltyContext ctxActiveSiege).context.siegeParticipant = true ∧
    (deriveDeathPenaltyContext ctxActiveSiege).pkDropSuppressed = true ∧
    (deriveDeathPenaltyContext ctxArena).context.arena = true ∧
    (deriveDeathPenaltyContext ctxArena).pkDropSuppressed = true ∧
    (deriveDeathPenaltyContext ctxDuel).context.duel = true ∧
    (deriveDeathPenaltyContext ctxDuel).pkDropSuppressed = false ∧
    (deriveDeathPenaltyContext ctxPvpPlayer).context.pvpZone = true ∧
    (deriveDeathPenaltyContext ctxOutgoingWar).context.clanWar = true ∧
    (deriveDeathPenaltyContext ctxIncomingWar).context.clanWar = true ∧
    (deriveDeathPenaltyContext ctxRealEnemy).context.clanWar = true ∧
    (deriveDeathPenaltyContext ctxVictimFlags).context.clanWar = true ∧
    (deriveDeathPenaltyContext ctxVictimFlags).context.killerPlayable = false ∧
    (deriveDeathPenaltyContext ctxEnemyPeace).context.peaceZero = true ∧
    (deriveDeathPenaltyContext ctxDontDecexp).context.dontDecexp = true ∧
    (deriveDeathPenaltyContext ctxSpecialZone).context.specialZone = true ∧
    (deriveDeathPenaltyContext ctxNoVictimClan).context.clanWar = false ∧
    (deriveDeathPenaltyContext ctxNpcWar).context.clanWar = false ∧
    (deriveDeathPenaltyContext ctxSummonWar).context.clanWar = true ∧
    (deriveDeathPenaltyContext ctxExplicitSiegeNpc).context.killerSiegeNpc = true ∧
    (deriveDeathPenaltyContext ctxExplicitSiegeParticipant).pkDropSuppressed = false ∧
    (deriveDeathPenaltyContext ctxWarFestival).context.quarterPenalty = true := by
  decide

/-- End-to-end outcomes of the derived contexts (flat 1000 EXP per level table,
`expBefore = 5000`, level 50): normal 40; enemy/war quarter 10; gated enemy
peace cell 0; arena/siege/PvP-zone/dontDecexp/explicit no-penalty 0. -/
theorem deriveDeathPenaltyLoss_known_values :
    deathPenaltyLoss 5000 50 78 (fun n => 1000 * n)
      (deriveDeathPenaltyContext ctxEmpty).context = 40 ∧
    deathPenaltyLoss 5000 50 78 (fun n => 1000 * n)
      (deriveDeathPenaltyContext ctxOutgoingWar).context = 10 ∧
    deathPenaltyLoss 5000 50 78 (fun n => 1000 * n)
      (deriveDeathPenaltyContext ctxIncomingWar).context = 10 ∧
    deathPenaltyLoss 5000 50 78 (fun n => 1000 * n)
      (deriveDeathPenaltyContext ctxEnemyPeace).context = 0 ∧
    deathPenaltyLoss 5000 50 78 (fun n => 1000 * n)
      (deriveDeathPenaltyContext ctxSiegeGuard).context = 0 ∧
    deathPenaltyLoss 5000 50 78 (fun n => 1000 * n)
      (deriveDeathPenaltyContext ctxArena).context = 0 ∧
    deathPenaltyLoss 5000 50 78 (fun n => 1000 * n)
      (deriveDeathPenaltyContext ctxPvpPlayer).context = 0 ∧
    deathPenaltyLoss 5000 50 78 (fun n => 1000 * n)
      (deriveDeathPenaltyContext ctxDontDecexp).context = 0 ∧
    deathPenaltyLoss 5000 50 78 (fun n => 1000 * n)
      (deriveDeathPenaltyContext ctxExplicitNoPenalty).context = 0 := by
  decide

end C4Spec.Proofs.DeathPenalty
