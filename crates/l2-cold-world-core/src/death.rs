#![forbid(unsafe_code)]

//! Chronicle 4 death EXP penalty rules.
//!
//! Level-bracket loss comes from the canonical C4 rule
//! `l2_c4_rules_core::death_exp_loss_bps` (10% / 7% / 4% for L1-19 / L20-39 /
//! L40+, quartered in a clan war or Seven Signs festival). The loss applies to
//! the C4 `levelInterval` (the EXP needed for the next level, or the last
//! interval at `maxLevel`) with JavaScript `Math.round` semantics, and mirrors
//! `DeathExperience.noPenaltyReason` for Lucky protection and the no-penalty
//! contexts (arena/event/duel/PvP zone/siege participant).

use l2_c4_rules_core::death_exp_loss_bps;

/// `DeathExperience` no-penalty context flags.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DeathPenaltyContext {
    /// Explicit `noPenalty` override.
    pub explicit_no_penalty: bool,
    pub arena: bool,
    pub event: bool,
    pub duel: bool,
    pub pvp_zone: bool,
    pub siege_zone: bool,
    pub siege_participant: bool,
    pub killer_playable: bool,
    pub killer_siege_npc: bool,
    pub clan_war: bool,
    pub festival: bool,
    /// `context.lucky` bypass (applies at any level when the caller knows it).
    pub lucky: bool,
    /// The victim knows the Lucky passive (skill 194); protects levels 1-4.
    pub lucky_skill: bool,
}

impl DeathPenaltyContext {
    #[inline]
    pub fn quarter_penalty(&self) -> bool {
        self.clan_war || self.festival
    }
}

/// Result of `DeathExperience.calculateLoss`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeathPenaltyOutcome {
    pub eligible: bool,
    pub reason: &'static str,
    pub level: i32,
    pub exp_before: i64,
    pub exp_lost: i64,
    pub exp_after: i64,
}

/// `DeathExperience.hasLuckyProtection`: Lucky (skill 194) protects levels 1-4.
#[inline]
pub fn has_lucky_protection(level: i32, knows_lucky_skill: bool) -> bool {
    level <= 4 && knows_lucky_skill
}

/// `DeathExperience.noPenaltyReason`: returns the JS reason string when the
/// death carries no EXP penalty.
#[inline]
pub fn death_no_penalty_reason(level: i32, ctx: DeathPenaltyContext) -> Option<&'static str> {
    if ctx.explicit_no_penalty {
        return Some("explicit_no_penalty");
    }
    if ctx.arena || ctx.event || ctx.duel {
        return Some(if ctx.arena {
            "arena"
        } else if ctx.event {
            "event"
        } else {
            "duel"
        });
    }
    if ctx.lucky || has_lucky_protection(level, ctx.lucky_skill) {
        return Some("lucky");
    }
    if ctx.pvp_zone && ctx.killer_playable && !ctx.siege_zone {
        return Some("pvp_zone");
    }
    if ctx.siege_zone
        && ctx.siege_participant
        && (ctx.killer_playable || ctx.killer_siege_npc)
    {
        return Some("siege_participant");
    }
    None
}

/// `DeathExperience.levelInterval`: the EXP interval for `level` from the
/// 0-indexed C4 experience table, clamping at `max_level` like the JS helper:
/// `table[level] - table[level - 1]` below the cap, `table[max - 1] - table[max - 2]`
/// at or above it. Returns `0` for unusable inputs instead of throwing.
pub fn death_level_interval(level: i32, max_level: u32, thresholds: &[u64]) -> i64 {
    let lv = level.max(1) as u32;
    let cap = max_level.max(1);
    let interval = if lv >= cap {
        if cap >= 2 {
            let hi = thresholds.get((cap - 1) as usize).copied().unwrap_or(0);
            let lo = thresholds.get((cap - 2) as usize).copied().unwrap_or(0);
            hi.saturating_sub(lo)
        } else {
            0
        }
    } else {
        let hi = thresholds.get(lv as usize).copied().unwrap_or(0);
        let lo = thresholds.get((lv - 1) as usize).copied().unwrap_or(0);
        hi.saturating_sub(lo)
    };
    interval.min(i64::MAX as u64) as i64
}

/// C4 death EXP loss: bracket basis points applied to the character's level
/// interval with JavaScript `Math.round` (ties toward +infinity).
#[inline]
pub fn death_experience_loss(
    level: i32,
    max_level: u32,
    thresholds: &[u64],
    quarter_penalty: bool,
) -> i64 {
    let interval = death_level_interval(level, max_level, thresholds);
    // Delegate the half-up rounding/overflow contract to the verified shared rule
    // source: `floor((2 * interval * bps + 10000) / 20000)` == JS
    // `Math.round(interval * (bps / 100) / 100)` and matches the pre-cutover
    // `DeathExperience.calculateLoss` operation order.
    let bps = death_exp_loss_bps(level.max(1) as u32, quarter_penalty);
    l2_c4_rules_core::death_exp_loss(interval.max(0) as u64, bps).unwrap_or(0) as i64
}

/// `DeathExperience.calculateLoss` over C4 bracketed percentages.
pub fn death_penalty(
    exp_before: i64,
    level: i32,
    max_level: u32,
    thresholds: &[u64],
    ctx: DeathPenaltyContext,
) -> DeathPenaltyOutcome {
    let exp_before = exp_before.max(0);
    let level = level.max(1);
    if let Some(reason) = death_no_penalty_reason(level, ctx) {
        return DeathPenaltyOutcome {
            eligible: false,
            reason,
            level,
            exp_before,
            exp_lost: 0,
            exp_after: exp_before,
        };
    }
    let loss = death_experience_loss(level, max_level, thresholds, ctx.quarter_penalty());
    let exp_after = exp_before.saturating_sub(loss).max(0);
    let exp_lost = exp_before - exp_after;
    DeathPenaltyOutcome {
        eligible: exp_lost > 0,
        reason: if exp_lost > 0 {
            "c4_death_penalty"
        } else {
            "no_experience_to_lose"
        },
        level,
        exp_before,
        exp_lost,
        exp_after,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Uniform 1000-EXP intervals so bracket percentages read directly.
    fn flat_table() -> Vec<u64> {
        (0..=80u64).map(|i| i * 1000).collect()
    }

    #[test]
    fn bracket_loss_uses_c4_percentages_on_level_interval() {
        let table = flat_table();
        // Levels 10/19: 10%, 20/39: 7%, 40/78: 4%.
        assert_eq!(death_level_interval(10, 78, &table), 1000);
        assert_eq!(death_experience_loss(10, 78, &table, false), 100);
        assert_eq!(death_experience_loss(19, 78, &table, false), 100);
        assert_eq!(death_experience_loss(20, 78, &table, false), 70);
        assert_eq!(death_experience_loss(39, 78, &table, false), 70);
        assert_eq!(death_experience_loss(40, 78, &table, false), 40);
        assert_eq!(death_experience_loss(78, 78, &table, false), 40);

        // Quarter penalty in clan war / festival; ties round toward +infinity.
        assert_eq!(death_experience_loss(10, 78, &table, true), 25);
        assert_eq!(death_experience_loss(20, 78, &table, true), 18);
        assert_eq!(death_experience_loss(40, 78, &table, true), 10);

        // Level 1..4: bracket still 10% for the pure helper (Lucky is context).
        assert_eq!(death_experience_loss(1, 78, &table, false), 100);
    }

    #[test]
    fn realistic_interval_rounding() {
        // Real C4 thresholds: level 10 interval = 71201 - 48229 = 22972.
        let table = [0u64, 68, 363, 1168, 2884, 6038, 11287, 19423, 31378, 48229, 71201];
        assert_eq!(death_level_interval(10, 78, &table), 22972);
        assert_eq!(death_experience_loss(10, 78, &table, false), 2297); // 10%
        assert_eq!(death_experience_loss(10, 78, &table, true), 574); // 2.5% of 22972 = 574.3
        // At or above maxLevel the JS helper uses the final interval
        // (table[max - 1] - table[max - 2]): for maxLevel 10 that is
        // 48229 - 31378 = 16851.
        assert_eq!(death_level_interval(10, 10, &table), 16851);
        assert_eq!(death_level_interval(11, 10, &table), 16851);
        assert_eq!(death_experience_loss(10, 10, &table, false), 1685); // 10% of 16851 = 1685.1
    }

    #[test]
    fn no_penalty_contexts_and_lucky() {
        let table = flat_table();
        let base = DeathPenaltyContext::default();

        // Level 10 without Lucky: penalized.
        let out = death_penalty(5000, 10, 78, &table, base);
        assert!(out.eligible);
        assert_eq!(out.reason, "c4_death_penalty");
        assert_eq!(out.exp_lost, 100);
        assert_eq!(out.exp_after, 4900);

        // Lucky skill protects levels 1-4 only.
        let lucky_skill = DeathPenaltyContext { lucky_skill: true, ..base };
        let out = death_penalty(5000, 4, 78, &table, lucky_skill);
        assert!(!out.eligible);
        assert_eq!(out.reason, "lucky");
        assert_eq!(out.exp_lost, 0);
        assert_eq!(out.exp_after, 5000);
        assert_eq!(death_no_penalty_reason(4, lucky_skill), Some("lucky"));
        assert_eq!(death_no_penalty_reason(5, lucky_skill), None);
        let out = death_penalty(5000, 5, 78, &table, lucky_skill);
        assert!(out.eligible);
        assert_eq!(out.exp_lost, 100);

        // context.lucky bypass applies at any level.
        let ctx_lucky = DeathPenaltyContext { lucky: true, ..base };
        assert_eq!(death_no_penalty_reason(60, ctx_lucky), Some("lucky"));

        // Explicit/arena/event/duel/PvP-zone/siege exemptions.
        assert_eq!(
            death_no_penalty_reason(50, DeathPenaltyContext { explicit_no_penalty: true, ..base }),
            Some("explicit_no_penalty")
        );
        assert_eq!(
            death_no_penalty_reason(50, DeathPenaltyContext { arena: true, ..base }),
            Some("arena")
        );
        assert_eq!(
            death_no_penalty_reason(50, DeathPenaltyContext { event: true, ..base }),
            Some("event")
        );
        assert_eq!(
            death_no_penalty_reason(50, DeathPenaltyContext { duel: true, ..base }),
            Some("duel")
        );
        let pvp = DeathPenaltyContext { pvp_zone: true, killer_playable: true, ..base };
        assert_eq!(death_no_penalty_reason(50, pvp), Some("pvp_zone"));
        // PvP zone without a playable killer is still penalized.
        let pvp_mob = DeathPenaltyContext { pvp_zone: true, ..base };
        assert_eq!(death_no_penalty_reason(50, pvp_mob), None);
        // Siege zone suppresses the PvP-zone reason; siege participants are exempt.
        let siege = DeathPenaltyContext {
            pvp_zone: true,
            siege_zone: true,
            siege_participant: true,
            killer_playable: true,
            ..base
        };
        assert_eq!(death_no_penalty_reason(50, siege), Some("siege_participant"));
        let siege_npc = DeathPenaltyContext {
            siege_zone: true,
            siege_participant: true,
            killer_siege_npc: true,
            ..base
        };
        assert_eq!(death_no_penalty_reason(50, siege_npc), Some("siege_participant"));
        let non_participant = DeathPenaltyContext {
            siege_zone: true,
            killer_playable: true,
            ..base
        };
        assert_eq!(death_no_penalty_reason(50, non_participant), None);

        // Clan war quartering is a context flag on an otherwise eligible death.
        let war = DeathPenaltyContext { clan_war: true, ..base };
        let out = death_penalty(5000, 10, 78, &table, war);
        assert_eq!(out.exp_lost, 25);
        let fest = DeathPenaltyContext { festival: true, ..base };
        assert_eq!(death_penalty(5000, 10, 78, &table, fest).exp_lost, 25);
    }

    #[test]
    fn no_experience_to_lose_and_zero_experience() {
        let table = flat_table();
        let base = DeathPenaltyContext::default();
        let out = death_penalty(0, 10, 78, &table, base);
        assert!(!out.eligible);
        assert_eq!(out.reason, "no_experience_to_lose");
        assert_eq!(out.exp_lost, 0);
        assert_eq!(out.exp_after, 0);

        // Losing more than the character holds floors at zero EXP.
        let out = death_penalty(50, 10, 78, &table, base);
        assert!(out.eligible);
        assert_eq!(out.exp_lost, 50);
        assert_eq!(out.exp_after, 0);
    }
}
