#![forbid(unsafe_code)]

//! Pure-safe C4 NPC combat-loop and wander/return-home rules
//! (`npc.ai.combat_loop`, `npc.ai.wander_return`).

/// Delay before a newly engaged NPC starts ticking combat actions (ms).
pub const NPC_COMBAT_START_DELAY_MS: u64 = 1_000;

/// 3D chase distance beyond which an NPC gives up on its current target.
pub const NPC_CHASE_GIVEUP_RANGE: f64 = 4_000.0;

/// Maximum vertical elevation gap (`|dZ|`) while an NPC chases a target.
pub const NPC_CHASE_MAX_Z_DIFF: f64 = 500.0;

/// 2D leash radius between a raid-boss minion and its living leader.
pub const RAID_MINION_LEASH_RANGE: f64 = 500.0;

/// 2D leash radius from spawn home for an engaged raid boss.
pub const RAID_BOSS_LEASH_RANGE: f64 = 1_500.0;

/// Boss HP ratio strictly below which raid healer minions cast heals (`< 50%`).
pub const RAID_HEALER_HP_THRESHOLD: f64 = 0.50;

/// Elevation gap above which a target without line of sight is treated as unreachable.
pub const RAID_UNREACHABLE_MAX_DZ: f64 = 250.0;

/// Duration (ms) a raid boss tolerates an unreachable target before teleporting home.
pub const RAID_UNREACHABLE_RESET_MS: u64 = 5_000;

/// Elapsed combat duration without completion after which an NPC times out (ms).
pub const NPC_ATTACK_TIMEOUT_MS: u64 = 120_000;

/// Default wander tick denominator (`1 / WANDER_WALK_RATE` chance per tick).
pub const WANDER_WALK_RATE: f64 = 30.0;

/// Maximum random drift offset from home along each axis.
pub const WANDER_DRIFT_RANGE: f64 = 200.0;

/// Territory-spawn away-from-home threshold radius.
pub const WANDER_TERRITORY_RADIUS: f64 = 300.0;

/// Fixed-spawn away-from-home threshold radius.
pub const WANDER_AWAY_THRESHOLD: f64 = 400.0;

/// L2Solo per-tick geodata check budget for NPC wandering.
pub const WANDER_MAX_GEO_CHECKS: usize = 32;

/// L2Solo concurrent active NPC wander cap.
pub const WANDER_MAX_ACTIVE_WALKS: usize = 128;

#[inline]
fn js_round(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 || x.abs() >= 4_503_599_627_370_496.0 {
        return x;
    }
    let t = x.trunc();
    let frac = x - t;
    if frac >= 0.5 {
        t + 1.0
    } else if frac < -0.5 {
        t - 1.0
    } else {
        t
    }
}

/// Whether an NPC should drop its target due to chase distance (`>= 4000`).
/// Non-finite distances return `true` (safe target drop).
#[inline]
pub fn npc_should_forget_target(distance_2d: f64) -> bool {
    !distance_2d.is_finite() || distance_2d >= NPC_CHASE_GIVEUP_RANGE
}

/// Whether an NPC should drop its target due to 3D chase distance (`>= 4000`)
/// or vertical gap (`|dz| > 500`). Non-finite inputs return `true`.
#[inline]
pub fn npc_should_forget_target_3d(distance_3d: f64, dz: f64) -> bool {
    !distance_3d.is_finite()
        || !dz.is_finite()
        || distance_3d >= NPC_CHASE_GIVEUP_RANGE
        || dz.abs() > NPC_CHASE_MAX_Z_DIFF
}

/// Whether a raid-boss minion has exceeded its `500u` leash to its living leader.
#[inline]
pub fn raid_minion_exceeds_leash(distance_from_leader_2d: f64) -> bool {
    !distance_from_leader_2d.is_finite() || distance_from_leader_2d > RAID_MINION_LEASH_RANGE
}

/// Whether an engaged raid boss has exceeded its spawn-home leash radius (`1500u`).
#[inline]
pub fn raid_boss_exceeds_leash(distance_from_home_2d: f64) -> bool {
    !distance_from_home_2d.is_finite() || distance_from_home_2d > RAID_BOSS_LEASH_RANGE
}

/// Whether a raid boss target is unreachable (no LOS or excessive elevation gap
/// sustained for at least `RAID_UNREACHABLE_RESET_MS`).
#[inline]
pub fn raid_target_unreachable(has_los: bool, dz: f64, elapsed_unreachable_ms: u64) -> bool {
    let blocked = !has_los || !dz.is_finite() || dz.abs() > RAID_UNREACHABLE_MAX_DZ;
    blocked && elapsed_unreachable_ms >= RAID_UNREACHABLE_RESET_MS
}

/// Whether an NPC combat engagement has exceeded `NPC_ATTACK_TIMEOUT_MS`.
#[inline]
pub fn npc_attack_timed_out(elapsed_ms: u64) -> bool {
    elapsed_ms >= NPC_ATTACK_TIMEOUT_MS
}

/// Whether a target at `dist_3d` lies within `atk_range + 1.0`.
#[inline]
pub fn npc_in_attack_range(dist_3d: f64, atk_range: f64) -> bool {
    dist_3d.is_finite() && atk_range.is_finite() && atk_range >= 0.0 && dist_3d <= atk_range + 1.0
}

/// Inputs for one NPC combat-loop action choice (`npc.ai.combat_loop`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct NpcCombatLoopInput {
    pub target_valid: bool,
    pub target_dead: bool,
    pub target_fake_dead: bool,
    pub distance_2d: Option<f64>,
    pub elapsed_ms: Option<u64>,
    pub impaired: bool,
    pub sees: Option<bool>,
    pub in_range: Option<bool>,
    pub straight_walk: Option<bool>,
}

/// Returns `(action, optional_native_action)` for the combat-loop decision.
#[inline]
pub fn decide_npc_combat_action(input: &NpcCombatLoopInput) -> (&'static str, Option<&'static str>) {
    if !input.target_valid || input.target_dead || input.target_fake_dead {
        return ("end_fight", None);
    }
    if input.distance_2d.is_some_and(npc_should_forget_target)
        || input.elapsed_ms.is_some_and(npc_attack_timed_out)
    {
        return ("forget_target_retarget", Some("end_fight"));
    }
    if input.impaired {
        return ("wait_preserve_target", None);
    }
    match input.sees {
        Some(false) => {
            if input.straight_walk == Some(true) {
                ("move_straight", None)
            } else {
                ("request_astar_path", None)
            }
        }
        Some(true) if input.in_range == Some(true) => ("attack_or_skill", None),
        Some(true) => ("move_straight", None),
        None => ("wait_preserve_target", None),
    }
}

/// Inputs for deciding whether an NPC may wander (`npc.ai.wander_return`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct WanderEligibilityInput<'a> {
    pub kind: &'a str,
    pub has_spawn_def: bool,
    pub siege_guard: bool,
    pub excluded: bool,
    pub raid_boss: bool,
    pub summon: bool,
    pub pet: bool,
    pub minion: bool,
    pub quest_monster: bool,
    pub town_guard: bool,
    pub alive: bool,
    pub in_combat: bool,
    pub in_motion: bool,
    pub blocked: bool,
    pub invisible: bool,
    pub walk_spd: f64,
}

/// Evaluates whether an NPC is eligible to start a random wander step.
#[inline]
pub fn is_npc_wander_eligible(input: &WanderEligibilityInput<'_>) -> bool {
    input.kind == "Monster"
        && (input.has_spawn_def || input.siege_guard)
        && !input.excluded
        && !input.raid_boss
        && !input.summon
        && !input.pet
        && !input.minion
        && !input.quest_monster
        && !input.town_guard
        && input.alive
        && !input.in_combat
        && !input.in_motion
        && !input.blocked
        && !input.invisible
        && input.walk_spd.is_finite()
        && input.walk_spd > 0.0
}

/// Evaluates whether an NPC is considered away from home.
#[inline]
pub fn npc_is_away_from_home(
    distance_2d: f64,
    inside_from: Option<bool>,
    home_inside: Option<bool>,
) -> bool {
    if !distance_2d.is_finite() {
        return false;
    }
    match (inside_from, home_inside) {
        (Some(in_from), Some(in_home)) => {
            (distance_2d > WANDER_TERRITORY_RADIUS || !in_from) && in_home
        }
        _ => distance_2d > WANDER_AWAY_THRESHOLD,
    }
}

/// Computes `(away, dest_x, dest_y, dest_z)` for one wander/return-home step.
#[inline]
pub fn compute_wander_destination(
    from_x: f64,
    from_y: f64,
    from_z: f64,
    home_x: f64,
    home_y: f64,
    random: f64,
    max_step: f64,
) -> (bool, f64, f64, f64) {
    if !from_x.is_finite()
        || !from_y.is_finite()
        || !from_z.is_finite()
        || !home_x.is_finite()
        || !home_y.is_finite()
        || !random.is_finite()
        || !max_step.is_finite()
    {
        return (false, from_x, from_y, from_z);
    }
    let dist_home = (from_x - home_x).hypot(from_y - home_y);
    let away = dist_home > WANDER_AWAY_THRESHOLD;
    let (target_x, target_y) = if away {
        (home_x, home_y)
    } else {
        let offset = (random * (WANDER_DRIFT_RANGE * 2.0)).floor() - WANDER_DRIFT_RANGE;
        (home_x + offset, home_y + offset)
    };
    let dx = target_x - from_x;
    let dy = target_y - from_y;
    let step_dist = dx.hypot(dy);
    let ratio = (max_step.max(0.0) / step_dist.max(1.0)).min(1.0);
    (
        away,
        js_round(from_x + dx * ratio),
        js_round(from_y + dy * ratio),
        from_z,
    )
}

/// Evaluates whether a wander tick triggers for `random` in `[0, 1)` and `walk_rate`.
#[inline]
pub fn should_wander_this_tick(random: f64, walk_rate: f64) -> bool {
    random.is_finite()
        && walk_rate.is_finite()
        && random >= 0.0
        && random < 1.0
        && walk_rate > 0.0
        && (random * walk_rate).floor() == 0.0
}

/// Raid-boss / minion template fields scaled by `npc.raid_entity_balance`.
#[inline]
pub fn is_raid_weakened_field(field: &str) -> bool {
    matches!(field, "pAtk" | "pDef" | "mAtk" | "mDef" | "maxHp" | "revHp")
}

/// Applies the raid-boss balance scale to a non-negative raw stat (`max(1, Math.round(raw * scale))`).
/// Matches ECMA-262 `Math.round` for non-negative finite `f64` without `(x + 0.5).floor()` precision drift.
/// Returns `None` for negative/non-finite inputs, non-positive scale, or values beyond `i64::MAX`.
#[inline]
pub fn weaken_raid_stat(raw_value: f64, scale: f64) -> Option<i64> {
    if !raw_value.is_finite() || raw_value < 0.0 || !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let prod = raw_value * scale;
    if !prod.is_finite() {
        return None;
    }
    let f = prod.floor();
    let rounded = if prod - f >= 0.5 { f + 1.0 } else { f };
    if !rounded.is_finite() || rounded >= 9_223_372_036_854_775_808.0 {
        return None;
    }
    Some((rounded as i64).max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combat_loop_boundaries_and_decisions() {
        assert!(!npc_should_forget_target(1_500.0));
        assert!(!npc_should_forget_target(3_999.0));
        assert!(npc_should_forget_target(4_000.0));
        assert!(npc_should_forget_target(f64::NAN));
        assert!(!npc_should_forget_target_3d(3_999.0, 500.0));
        assert!(!npc_should_forget_target_3d(3_999.0, -500.0));
        assert!(npc_should_forget_target_3d(4_000.0, 0.0));
        assert!(npc_should_forget_target_3d(100.0, 501.0));
        assert!(npc_should_forget_target_3d(100.0, -501.0));
        assert!(npc_should_forget_target_3d(f64::INFINITY, 0.0));
        assert!(npc_should_forget_target_3d(100.0, f64::NAN));
        // True 3D diagonal: horiz=3980, dz=450 -> d3=4005.36 >= 4000 (drop).
        assert!(npc_should_forget_target_3d(3_980.0_f64.hypot(450.0), 450.0));
        // True 3D diagonal: horiz=3900, dz=499 -> d3=3931.79 < 4000 (keep).
        assert!(!npc_should_forget_target_3d(3_900.0_f64.hypot(499.0), 499.0));
        assert!(!npc_attack_timed_out(119_999));
        assert!(npc_attack_timed_out(120_000));
        assert!(npc_in_attack_range(101.0, 100.0));
        assert!(!npc_in_attack_range(102.0, 100.0));
        assert!(!npc_in_attack_range(f64::NAN, 100.0));

        assert_eq!(
            decide_npc_combat_action(&NpcCombatLoopInput {
                target_valid: false,
                ..Default::default()
            }),
            ("end_fight", None)
        );
        assert_eq!(
            decide_npc_combat_action(&NpcCombatLoopInput {
                target_valid: true,
                distance_2d: Some(4_000.0),
                ..Default::default()
            }),
            ("forget_target_retarget", Some("end_fight"))
        );
        assert_eq!(
            decide_npc_combat_action(&NpcCombatLoopInput {
                target_valid: true,
                impaired: true,
                ..Default::default()
            }),
            ("wait_preserve_target", None)
        );
        assert_eq!(
            decide_npc_combat_action(&NpcCombatLoopInput {
                target_valid: true,
                sees: Some(false),
                straight_walk: Some(false),
                ..Default::default()
            }),
            ("request_astar_path", None)
        );
        assert_eq!(
            decide_npc_combat_action(&NpcCombatLoopInput {
                target_valid: true,
                sees: Some(true),
                in_range: Some(true),
                ..Default::default()
            }),
            ("attack_or_skill", None)
        );
    }

    #[test]
    fn wander_eligibility_away_and_step_limiting() {
        let base = WanderEligibilityInput {
            kind: "Monster",
            has_spawn_def: true,
            alive: true,
            walk_spd: 40.0,
            ..Default::default()
        };
        assert!(is_npc_wander_eligible(&base));
        assert!(!is_npc_wander_eligible(&WanderEligibilityInput { excluded: true, ..base }));
        assert!(!is_npc_wander_eligible(&WanderEligibilityInput { walk_spd: 0.0, ..base }));
        assert!(is_npc_wander_eligible(&WanderEligibilityInput {
            has_spawn_def: false,
            siege_guard: true,
            ..base
        }));

        assert!(!npc_is_away_from_home(400.0, None, None));
        assert!(npc_is_away_from_home(401.0, None, None));
        assert!(!npc_is_away_from_home(300.0, Some(true), Some(true)));
        assert!(npc_is_away_from_home(301.0, Some(true), Some(true)));
        assert!(npc_is_away_from_home(0.0, Some(false), Some(true)));
        assert!(!npc_is_away_from_home(500.0, Some(true), Some(false)));

        assert_eq!(
            compute_wander_destination(1000.0, 1000.0, 0.0, 1000.0, 1000.0, 0.0, 400.0),
            (false, 800.0, 800.0, 0.0)
        );
        assert_eq!(
            compute_wander_destination(1600.0, 1000.0, 0.0, 1000.0, 1000.0, 0.5, 400.0),
            (true, 1200.0, 1000.0, 0.0)
        );
        assert_eq!(
            compute_wander_destination(1600.0, 1000.0, 0.0, 1000.0, 1000.0, 0.5, f64::NAN),
            (false, 1600.0, 1000.0, 0.0)
        );
        assert_eq!(
            compute_wander_destination(1600.0, 1000.0, 0.0, 1000.0, 1000.0, 0.5, -50.0),
            (true, 1600.0, 1000.0, 0.0)
        );
        assert!(should_wander_this_tick(0.0, 30.0));
        assert!(should_wander_this_tick(0.03, 30.0));
        assert!(!should_wander_this_tick(0.04, 30.0));
        assert!(!should_wander_this_tick(1.0, 0.5));

        assert!(is_raid_weakened_field("maxHp"));
        assert!(!is_raid_weakened_field("maxMp"));
        assert!(!is_raid_weakened_field("exp"));
        assert_eq!(weaken_raid_stat(61.0, 0.75), Some(46));
        assert_eq!(weaken_raid_stat(857.0, 0.75), Some(643));
        assert_eq!(weaken_raid_stat(6.0, 0.75), Some(5));
        assert_eq!(weaken_raid_stat(348.0, 0.75), Some(261));
        assert_eq!(weaken_raid_stat(23712.0, 0.75), Some(17784));
        assert_eq!(weaken_raid_stat(117.62, 0.75), Some(88));
        assert_eq!(weaken_raid_stat(0.0, 0.75), Some(1));
        assert_eq!(weaken_raid_stat(0.49999999999999994, 1.0), Some(1));
        assert_eq!(weaken_raid_stat(4_503_599_627_370_497.0, 1.0), Some(4_503_599_627_370_497));
        assert_eq!(weaken_raid_stat(-1.0, 0.75), None);
        assert_eq!(weaken_raid_stat(f64::MAX, 1.0), None);
        assert_eq!(weaken_raid_stat(f64::NAN, 0.75), None);
        assert_eq!(weaken_raid_stat(100.0, 0.0), None);
    }

    #[test]
    fn raid_leash_and_unreachable_boundaries() {
        assert!(!raid_minion_exceeds_leash(500.0));
        assert!(raid_minion_exceeds_leash(500.1));
        assert!(raid_minion_exceeds_leash(f64::NAN));

        assert!(!raid_boss_exceeds_leash(1500.0));
        assert!(raid_boss_exceeds_leash(1500.1));
        assert!(raid_boss_exceeds_leash(f64::INFINITY));

        assert!(!raid_target_unreachable(true, 250.0, 5_000));
        assert!(!raid_target_unreachable(true, 250.1, 4_999));
        assert!(raid_target_unreachable(true, 250.1, 5_000));
        assert!(raid_target_unreachable(false, 0.0, 5_000));
        assert!(!raid_target_unreachable(false, 0.0, 4_999));
        assert!(raid_target_unreachable(true, f64::NAN, 5_000));
    }
}
