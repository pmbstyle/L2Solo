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
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DeathPenaltyContext {
    /// Explicit `noPenalty` override.
    pub explicit_no_penalty: bool,
    /// `context.reason`: custom reason used only when `explicit_no_penalty` is set.
    /// An absent or empty reason falls back to the fixed `explicit_no_penalty` tag
    /// (`context.reason || 'explicit_no_penalty'`).
    pub explicit_reason: Option<&'static str>,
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
    /// `[event]` / `dontDecexp` flag: suppresses EXP loss with highest priority.
    pub dont_decexp: bool,
    /// Peace cell flag: suppresses EXP loss against an enemy (`clan_war`).
    pub peace_cell: bool,
    /// Special zone flag: replaces clan-war quartering with `zone_multiplier`.
    pub special_zone: bool,
    /// Multiplier applied when `special_zone` is true (default `1.0`).
    pub zone_multiplier: f64,
}

impl Default for DeathPenaltyContext {
    fn default() -> Self {
        Self {
            explicit_no_penalty: false,
            explicit_reason: None,
            arena: false,
            event: false,
            duel: false,
            pvp_zone: false,
            siege_zone: false,
            siege_participant: false,
            killer_playable: false,
            killer_siege_npc: false,
            clan_war: false,
            festival: false,
            lucky: false,
            lucky_skill: false,
            dont_decexp: false,
            peace_cell: false,
            special_zone: false,
            zone_multiplier: 1.0,
        }
    }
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
        return Some(
            ctx.explicit_reason
                .filter(|reason| !reason.is_empty())
                .unwrap_or("explicit_no_penalty"),
        );
    }
    if ctx.arena || ctx.event {
        return Some(if ctx.arena { "arena" } else { "event" });
    }
    if ctx.dont_decexp {
        return Some("dont_decexp");
    }
    if ctx.duel {
        return Some("duel");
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

/// Raw damage source kind for `Die.js` death-context derivation, after a
/// summon/pet owner is resolved (`ReceivedHit` passes an owner-resolved
/// `killer`, and `Die.js` falls back to `context.source` when that is null).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DeathSourceKind {
    /// No source/killer (for example a lethal/trap/fall death without a killer id).
    #[default]
    None,
    /// The source is the victim itself (self-damage, `killer === actor`).
    SelfSource,
    /// Another playable character: an online player or a bot.
    Playable,
    /// An owned summon/pet resolved to its playable owner (other than the victim).
    OwnedSummon,
    /// A non-playable source: an NPC/monster or a summon whose owner did not resolve.
    Npc,
    /// A siege guard NPC (`killer?.siegeType === 'guard'`).
    SiegeGuard,
}

impl DeathSourceKind {
    /// Whether the source resolves to a playable acting character other than the victim.
    #[inline]
    pub fn killer_playable(self) -> bool {
        matches!(self, Self::Playable | Self::OwnedSummon)
    }

    /// Whether the source is a siege guard NPC (`killer?.siegeType === 'guard'`).
    #[inline]
    pub fn killer_siege_npc(self) -> bool {
        matches!(self, Self::SiegeGuard)
    }
}

/// Inputs to the `Die.js`/`DeathExperience` no-penalty context derivation.
///
/// Runtime-model fields (`source`, clan ids, `clan_war_outgoing`,
/// `active_siege_participant`, `arena`, `lucky_skill`) come from live state; the
/// `explicit_*`, `event`, `festival`, `pvp_zone` and `lucky` fields mirror the
/// explicit context flags `Die.js`/`DeathExperience` accept from callers.
/// `explicit_duel` is the direct `DeathExperience` `duel` flag (the arena/duel
/// participant path maps to `arena` in `Die.js`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DeathContextInputs {
    pub source: DeathSourceKind,
    pub victim_clan_id: i64,
    /// Acting player's clan id for a playable killer (owner-resolved for a summon/pet).
    pub killer_clan_id: i64,
    /// `ClanWarRuntime.between(killer, victim).outgoing`.
    pub clan_war_outgoing: bool,
    /// `ClanWarRuntime.between(killer, victim).incoming`.
    pub clan_war_incoming: bool,
    /// `Siege.Runtime.restartOptions(victim)` is non-null (active siege participant).
    pub active_siege_participant: bool,
    /// Victim arena/duel state (`arenaEphemeral || arenaDuelId || duelForActor`).
    pub arena: bool,
    /// Direct `DeathExperience` `duel` flag (not set by `Die.js`).
    pub explicit_duel: bool,
    pub event: bool,
    pub festival: bool,
    pub pvp_zone: bool,
    pub explicit_clan_war: bool,
    pub explicit_siege_zone: bool,
    pub explicit_siege_participant: bool,
    pub explicit_killer_siege_npc: bool,
    pub explicit_no_penalty: bool,
    pub explicit_reason: Option<&'static str>,
    pub lucky: bool,
    pub lucky_skill: bool,
    pub dont_decexp: bool,
    pub peace_cell: bool,
    pub special_zone: bool,
    pub zone_multiplier: f64,
}

impl Default for DeathContextInputs {
    fn default() -> Self {
        Self {
            source: DeathSourceKind::default(),
            victim_clan_id: 0,
            killer_clan_id: 0,
            clan_war_outgoing: false,
            clan_war_incoming: false,
            active_siege_participant: false,
            arena: false,
            explicit_duel: false,
            event: false,
            festival: false,
            pvp_zone: false,
            explicit_clan_war: false,
            explicit_siege_zone: false,
            explicit_siege_participant: false,
            explicit_killer_siege_npc: false,
            explicit_no_penalty: false,
            explicit_reason: None,
            lucky: false,
            lucky_skill: false,
            dont_decexp: false,
            peace_cell: false,
            special_zone: false,
            zone_multiplier: 1.0,
        }
    }
}

/// Derived `DeathPenaltyContext` plus the `Die.js` PK-drop exemption bit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DerivedDeathContext {
    pub context: DeathPenaltyContext,
    /// `Die.js` skips `PkDeathDrop.drop` when in an active siege or an
    /// arena/duel (`restartOptions(actor)` / `duelForActor(actor)` / ephemeral).
    pub pk_drop_suppressed: bool,
}

/// `Die.js` death-context derivation: `{source_kind, clan war, siege, arena,
/// event, festival, PvP zone, duel, explicit}` -> `DeathPenaltyContext` (the
/// object passed to `DeathExperience.applyDeathPenalty`), plus the PK-drop
/// suppression bit `Die.js` derives from the same state.
pub fn derive_death_penalty_context(inputs: DeathContextInputs) -> DerivedDeathContext {
    let killer_playable = inputs.source.killer_playable();
    let killer_siege_npc = inputs.source.killer_siege_npc() || inputs.explicit_killer_siege_npc;
    // JS: context.clanWar === true || !!killer && actor.clanId > 0 &&
    // (killer.clanId > 0 || killer.ownerId > 0) && (outgoing || incoming).
    // The acting-player clan is already owner-resolved; non-playable sources have
    // no clan relation (`between` resolves to neutral).
    let clan_war = inputs.explicit_clan_war
        || (killer_playable
            && inputs.victim_clan_id > 0
            && inputs.killer_clan_id > 0
            && (inputs.clan_war_outgoing || inputs.clan_war_incoming));
    // JS: siegeZone: !!siege || context.siegeZone === true;
    //     siegeParticipant: !!siege || context.siegeParticipant === true.
    let siege_zone = inputs.active_siege_participant || inputs.explicit_siege_zone;
    let siege_participant = inputs.active_siege_participant || inputs.explicit_siege_participant;
    let explicit_reason = if inputs.explicit_no_penalty {
        inputs.explicit_reason
    } else {
        None
    };
    let zone_multiplier = if inputs.zone_multiplier.is_finite() && inputs.zone_multiplier >= 0.0 {
        inputs.zone_multiplier
    } else {
        1.0
    };
    DerivedDeathContext {
        context: DeathPenaltyContext {
            explicit_no_penalty: inputs.explicit_no_penalty,
            explicit_reason,
            arena: inputs.arena,
            event: inputs.event,
            duel: inputs.explicit_duel,
            pvp_zone: inputs.pvp_zone,
            siege_zone,
            siege_participant,
            killer_playable,
            killer_siege_npc,
            clan_war,
            festival: inputs.festival,
            lucky: inputs.lucky,
            lucky_skill: inputs.lucky_skill,
            dont_decexp: inputs.dont_decexp,
            peace_cell: inputs.peace_cell,
            special_zone: inputs.special_zone,
            zone_multiplier,
        },
        // JS Die.js: if (!siege && !duelForActor(actor)) PkDeathDrop.drop(...);
        // PkDeathDrop.drop also refuses ephemeral arena sessions; `arena`
        // covers arenaEphemeral/duelForActor. `active_siege_participant` is the
        // native `Siege.Runtime.restartOptions` equivalent.
        pk_drop_suppressed: inputs.active_siege_participant || inputs.arena,
    }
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
    if ctx.clan_war && ctx.peace_cell {
        return DeathPenaltyOutcome {
            eligible: false,
            reason: "no_experience_to_lose",
            level,
            exp_before,
            exp_lost: 0,
            exp_after: exp_before,
        };
    }
    let loss = if ctx.special_zone {
        let base_loss = death_experience_loss(level, max_level, thresholds, false);
        let mul = if ctx.zone_multiplier.is_finite() && ctx.zone_multiplier >= 0.0 {
            ctx.zone_multiplier
        } else {
            1.0
        };
        (base_loss as f64 * mul).floor().clamp(0.0, i64::MAX as f64) as i64
    } else {
        death_experience_loss(level, max_level, thresholds, ctx.quarter_penalty())
    };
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

/// Canonical C4 v2.1 death EXP loss in half-basis-points (1/200 of 1%), before
/// applying `quarter_penalty`.
/// Linear ramp from 2000 (10.00%) at L1 down by 25 (0.125%) per level to a
/// floor of 800 (4.00%) at L49+.
#[inline]
pub fn c4_death_exp_loss_half_bps(level: u32, _quarter_penalty: bool) -> u32 {
    let lv = level.max(1);
    2000u32.saturating_sub((lv - 1).saturating_mul(25)).max(800)
}

/// Canonical C4 v2.1 death EXP loss amount using exact integer floor division:
/// `floor(interval * half_bps / 20_000)` (or `/ 80_000` when `quarter_penalty`).
#[inline]
pub fn c4_death_experience_loss(
    level: i32,
    max_level: u32,
    thresholds: &[u64],
    quarter_penalty: bool,
) -> i64 {
    let interval = death_level_interval(level, max_level, thresholds).max(0) as u128;
    let half_bps = u128::from(c4_death_exp_loss_half_bps(level.max(1) as u32, false));
    let denom = if quarter_penalty { 80_000 } else { 20_000 };
    ((interval * half_bps) / denom).min(i64::MAX as u128) as i64
}

/// Canonical C4 v2.1 `DeathExperience.calculateLoss` using the linear ramp and
/// integer floor division.
pub fn c4_death_penalty(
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
    if ctx.clan_war && ctx.peace_cell {
        return DeathPenaltyOutcome {
            eligible: false,
            reason: "no_experience_to_lose",
            level,
            exp_before,
            exp_lost: 0,
            exp_after: exp_before,
        };
    }
    let loss = if ctx.special_zone {
        let base_loss = c4_death_experience_loss(level, max_level, thresholds, false);
        let mul = if ctx.zone_multiplier.is_finite() && ctx.zone_multiplier >= 0.0 {
            ctx.zone_multiplier
        } else {
            1.0
        };
        (base_loss as f64 * mul).floor().clamp(0.0, i64::MAX as f64) as i64
    } else {
        c4_death_experience_loss(level, max_level, thresholds, ctx.quarter_penalty())
    };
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
    fn c4_death_ramp_and_floor_loss() {
        assert_eq!(c4_death_exp_loss_half_bps(1, false), 2000);
        assert_eq!(c4_death_exp_loss_half_bps(3, false), 1950);
        assert_eq!(c4_death_exp_loss_half_bps(5, false), 1900);
        assert_eq!(c4_death_exp_loss_half_bps(19, false), 1550);
        assert_eq!(c4_death_exp_loss_half_bps(39, false), 1050);
        assert_eq!(c4_death_exp_loss_half_bps(49, false), 800);
        assert_eq!(c4_death_exp_loss_half_bps(78, false), 800);
        assert_eq!(c4_death_exp_loss_half_bps(49, true), 800);
        let t = flat_table();
        assert_eq!(c4_death_experience_loss(4, 78, &t, false), 96);
        assert_eq!(c4_death_experience_loss(5, 78, &t, false), 95);
        assert_eq!(c4_death_experience_loss(10, 78, &t, true), 22);
        assert_eq!(
            c4_death_penalty(5000, 4, 78, &t, DeathPenaltyContext::default()).exp_lost,
            96
        );
        assert_eq!(
            c4_death_penalty(
                5000,
                4,
                78,
                &t,
                DeathPenaltyContext {
                    lucky_skill: true,
                    ..DeathPenaltyContext::default()
                }
            )
            .exp_lost,
            0
        );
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
            death_no_penalty_reason(
                50,
                DeathPenaltyContext {
                    explicit_no_penalty: true,
                    explicit_reason: Some("arena_custom"),
                    ..base
                }
            ),
            Some("arena_custom")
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

    #[test]
    fn explicit_custom_no_penalty_reason_matches_js() {
        let table = flat_table();
        let base = DeathPenaltyContext::default();
        // `context.reason || 'explicit_no_penalty'`: a non-empty custom reason wins.
        let custom = DeathPenaltyContext {
            explicit_no_penalty: true,
            explicit_reason: Some("arena_custom"),
            ..base
        };
        assert_eq!(death_no_penalty_reason(50, custom), Some("arena_custom"));
        let out = death_penalty(5000, 50, 78, &table, custom);
        assert!(!out.eligible);
        assert_eq!(out.reason, "arena_custom");
        assert_eq!(out.exp_lost, 0);
        assert_eq!(out.exp_after, 5000);

        // An empty reason is falsy in JS and falls back to the default tag.
        let empty = DeathPenaltyContext {
            explicit_no_penalty: true,
            explicit_reason: Some(""),
            ..base
        };
        assert_eq!(death_no_penalty_reason(50, empty), Some("explicit_no_penalty"));

        // A reason without the noPenalty flag is ignored.
        let reason_only = DeathPenaltyContext {
            explicit_no_penalty: false,
            explicit_reason: Some("arena_custom"),
            ..base
        };
        assert_eq!(death_no_penalty_reason(50, reason_only), None);
        assert_eq!(death_penalty(5000, 50, 78, &table, reason_only).reason, "c4_death_penalty");

        // Explicit wins over arena/lucky/clan-war quartering.
        let over = DeathPenaltyContext {
            explicit_no_penalty: true,
            explicit_reason: Some("custom"),
            arena: true,
            lucky: true,
            clan_war: true,
            ..base
        };
        assert_eq!(death_no_penalty_reason(50, over), Some("custom"));
        assert_eq!(death_penalty(5000, 50, 78, &table, over).exp_lost, 0);
    }

    #[test]
    fn derivation_maps_state_flags_to_death_context() {
        let table = flat_table();
        let base = DeathContextInputs::default();

        // No killer: no exemptions and no PK-drop suppression; the penalty applies.
        let none = derive_death_penalty_context(base);
        assert_eq!(none.context, DeathPenaltyContext::default());
        assert!(!none.pk_drop_suppressed);

        // A playable killer alone sets only killer_playable.
        let player = derive_death_penalty_context(DeathContextInputs {
            source: DeathSourceKind::Playable,
            ..base
        });
        assert!(player.context.killer_playable);
        assert!(!player.context.siege_zone && !player.context.siege_participant);

        // Active siege participant + playable killer: both siege flags, exemption,
        // and PK drop suppressed (Die.js `!siege`).
        let siege = derive_death_penalty_context(DeathContextInputs {
            source: DeathSourceKind::Playable,
            active_siege_participant: true,
            ..base
        });
        assert!(siege.context.siege_zone && siege.context.siege_participant);
        assert!(siege.pk_drop_suppressed);
        let out = death_penalty(5000, 50, 78, &table, siege.context);
        assert!(!out.eligible);
        assert_eq!(out.reason, "siege_participant");

        // A lethal/trap/fall death with no killer inside an active siege keeps the
        // siege flags and PK-drop skip, but is NOT exempt (needs a playable or
        // siege-NPC killer).
        let siege_no_killer = derive_death_penalty_context(DeathContextInputs {
            active_siege_participant: true,
            ..base
        });
        assert!(siege_no_killer.context.siege_zone && siege_no_killer.context.siege_participant);
        assert!(!siege_no_killer.context.killer_playable);
        assert!(siege_no_killer.pk_drop_suppressed);
        let out = death_penalty(5000, 50, 78, &table, siege_no_killer.context);
        assert!(out.eligible);
        assert_eq!(out.exp_lost, 40);

        // A siege guard NPC (no playable killer) still exempts a siege participant.
        let guard = derive_death_penalty_context(DeathContextInputs {
            source: DeathSourceKind::SiegeGuard,
            active_siege_participant: true,
            ..base
        });
        assert!(guard.context.killer_siege_npc && !guard.context.killer_playable);
        assert_eq!(
            death_penalty(5000, 50, 78, &table, guard.context).reason,
            "siege_participant"
        );

        // Outgoing clan war quarters only with a playable acting player and both clans.
        let war = derive_death_penalty_context(DeathContextInputs {
            source: DeathSourceKind::Playable,
            victim_clan_id: 100,
            killer_clan_id: 200,
            clan_war_outgoing: true,
            ..base
        });
        assert!(war.context.clan_war);
        assert_eq!(death_penalty(5000, 50, 78, &table, war.context).exp_lost, 10);
        let war_summon = derive_death_penalty_context(DeathContextInputs {
            source: DeathSourceKind::OwnedSummon,
            victim_clan_id: 100,
            killer_clan_id: 200,
            clan_war_outgoing: true,
            ..base
        });
        assert!(war_summon.context.killer_playable && war_summon.context.clan_war);
        // Only incoming war (outgoing false) does not quarter.
        let war_incoming = derive_death_penalty_context(DeathContextInputs {
            source: DeathSourceKind::Playable,
            victim_clan_id: 100,
            killer_clan_id: 200,
            ..base
        });
        assert!(!war_incoming.context.clan_war);
        // A non-playable killer has no clan relation even when the flag is set.
        let war_npc = derive_death_penalty_context(DeathContextInputs {
            source: DeathSourceKind::Npc,
            victim_clan_id: 100,
            killer_clan_id: 200,
            clan_war_outgoing: true,
            ..base
        });
        assert!(!war_npc.context.clan_war);

        // Arena suppresses the penalty and the PK drop; direct `duel` only the penalty.
        let arena = derive_death_penalty_context(DeathContextInputs { arena: true, ..base });
        assert_eq!(
            death_penalty(5000, 50, 78, &table, arena.context).reason,
            "arena"
        );
        assert!(arena.pk_drop_suppressed);
        let duel = derive_death_penalty_context(DeathContextInputs {
            explicit_duel: true,
            ..base
        });
        assert_eq!(
            death_penalty(5000, 50, 78, &table, duel.context).reason,
            "duel"
        );
        assert!(!duel.pk_drop_suppressed, "Die.js does not consult context.duel for PK drop");

        // Explicit context flags OR with derived state; explicit no-penalty wins.
        let explicit = derive_death_penalty_context(DeathContextInputs {
            source: DeathSourceKind::Playable,
            explicit_siege_zone: true,
            explicit_siege_participant: true,
            explicit_no_penalty: true,
            explicit_reason: Some("war_holiday"),
            ..base
        });
        assert!(explicit.context.siege_zone && explicit.context.siege_participant);
        assert_eq!(explicit.context.explicit_reason, Some("war_holiday"));
        assert_eq!(death_no_penalty_reason(50, explicit.context), Some("war_holiday"));
        // Explicit siege flags alone do not suppress PK drop; only active siege/arena does.
        assert!(!explicit.pk_drop_suppressed);
        // A reason without noPenalty is dropped from the derived context.
        let ignored = derive_death_penalty_context(DeathContextInputs {
            explicit_reason: Some("arena_custom"),
            ..base
        });
        assert_eq!(ignored.context.explicit_reason, None);
        assert_eq!(death_no_penalty_reason(50, ignored.context), None);
    }
}
