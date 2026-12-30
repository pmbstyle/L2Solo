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

/// Returns `true` when a living raid leader or minion is strictly below
/// [`RAID_HEALER_HP_THRESHOLD`] (`< 50%`) and eligible for a raid healer cast.
#[inline]
pub fn raid_healer_should_heal(boss_hp: f64, boss_max_hp: f64) -> bool {
    if !boss_hp.is_finite() || !boss_max_hp.is_finite() || boss_max_hp <= 0.0 || boss_hp <= 0.0 {
        return false;
    }
    let ratio = boss_hp / boss_max_hp;
    ratio.is_finite() && ratio < RAID_HEALER_HP_THRESHOLD
}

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

/// Maximum consecutive pathfinding failures before a normal NPC drops its target (`> 16`).
pub const NPC_MAX_PATHFIND_FAILS: u32 = 16;

/// Consecutive pathfinding failures after which a regular raid boss teleports
/// onto a close-range target (`> 10` and `dist_3d < 1000`).
pub const RAID_BOSS_STUCK_TELEPORT_FAILS: u32 = 10;

/// Maximum 3D distance for a regular raid boss anti-glitch teleport.
pub const RAID_BOSS_STUCK_TELEPORT_RANGE: f64 = 1_000.0;

/// Interval (ms) for a regular raid boss's `RandomizeAttackDesire` roll (60s).
pub const RAID_BOSS_RANDOMIZE_INTERVAL_MS: u64 = 60_000;

/// Probability (`1 / 5`) that a regular raid boss randomizes hate on each 60s tick.
pub const RAID_BOSS_RANDOMIZE_CHANCE: f64 = 0.2;

/// Interval (ms) for a regular raid minion's periodic follow/leash/randomize timer (2s).
pub const RAID_MINION_TIMER_INTERVAL_MS: u64 = 2_000;

/// Probability (`1 / 3`) that a regular raid minion randomizes hate on each 2s tick.
pub const RAID_MINION_RANDOMIZE_CHANCE: f64 = 1.0 / 3.0;

/// Number of recent world positions retained for corner-rounding sight fallback.
pub const SIGHT_HISTORY_LEN: usize = 10;

/// Maximum sight-line straight-walk distance checked before pathfinding fallback.
pub const PASSING_POS_MAX_SIGHT_DIST: f64 = 4_096.0;

/// Bounded A* node budget for NPC corner-rounding sight fallback.
pub const PASSING_POS_PATHFIND_MAX_NODES: u32 = 1_000;

/// Maximum retained entries per NPC hate table (evicts lowest-hate entry when full).
pub const MAX_NPC_HATE_ENTRIES: usize = 64;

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
    npc_should_forget_target(distance_3d) || !dz.is_finite() || dz.abs() > NPC_CHASE_MAX_Z_DIFF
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

/// Whether an NPC has exceeded the consecutive pathfinding failure cap (`> 16`).
#[inline]
pub const fn npc_pathfind_failed_out(fail_count: u32) -> bool {
    fail_count > NPC_MAX_PATHFIND_FAILS
}

/// Whether a regular raid boss should anti-glitch teleport onto its target
/// (`fail_count > 10 && dist_3d < 1000`).
#[inline]
pub fn raid_boss_should_anti_glitch_teleport(fail_count: u32, dist_3d: f64) -> bool {
    fail_count > RAID_BOSS_STUCK_TELEPORT_FAILS
        && dist_3d.is_finite()
        && dist_3d < RAID_BOSS_STUCK_TELEPORT_RANGE
}

#[inline]
const fn map_hollow_axis(roll: u32) -> i32 {
    let m = (roll % 300) as i32;
    if m < 150 {
        m - 200
    } else {
        m - 100
    }
}

/// Maps two integer RNG rolls onto the C4 hollow minion spawn ring
/// `[-200..=-51] U [50..=199]` on each axis.
#[inline]
pub const fn sample_hollow_minion_offset(roll_x: u32, roll_y: u32) -> (i32, i32) {
    (map_hollow_axis(roll_x), map_hollow_axis(roll_y))
}

/// Fixed 10-slot circular history buffer of recent positions used for
/// `GetPassingPosOnSight` corner-rounding fallback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SightPosRing {
    slots: [Option<(i32, i32, i32)>; SIGHT_HISTORY_LEN],
    next: usize,
}

impl Default for SightPosRing {
    fn default() -> Self {
        Self::new()
    }
}

impl SightPosRing {
    #[inline]
    pub const fn new() -> Self {
        Self {
            slots: [None; SIGHT_HISTORY_LEN],
            next: 0,
        }
    }

    #[inline]
    pub fn push(&mut self, pos: (i32, i32, i32)) {
        // Deduplicate consecutive identical cells to maximize distinct stepping stones.
        let last_idx = if self.next == 0 {
            SIGHT_HISTORY_LEN - 1
        } else {
            self.next - 1
        };
        if self.slots[last_idx] == Some(pos) {
            return;
        }
        self.slots[self.next] = Some(pos);
        self.next = (self.next + 1) % SIGHT_HISTORY_LEN;
    }

    /// Iterates stored positions from most recent to oldest.
    pub fn iter_recent(&self) -> impl Iterator<Item = (i32, i32, i32)> + '_ {
        (0..SIGHT_HISTORY_LEN).filter_map(move |offset| {
            let idx = (self.next + SIGHT_HISTORY_LEN - 1 - offset) % SIGHT_HISTORY_LEN;
            self.slots[idx]
        })
    }

    #[inline]
    pub fn clear(&mut self) {
        self.slots = [None; SIGHT_HISTORY_LEN];
        self.next = 0;
    }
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
    if input.distance_2d.is_some_and(|d| npc_should_forget_target(d))
        || input.elapsed_ms.is_some_and(|ms| npc_attack_timed_out(ms))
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

    #[test]
    fn pathfind_fail_caps_hollow_ring_and_sight_history() {
        assert!(!npc_pathfind_failed_out(16));
        assert!(npc_pathfind_failed_out(17));
        assert!(!raid_boss_should_anti_glitch_teleport(10, 500.0));
        assert!(raid_boss_should_anti_glitch_teleport(11, 999.9));
        assert!(!raid_boss_should_anti_glitch_teleport(11, 1_000.0));
        assert!(!raid_boss_should_anti_glitch_teleport(11, f64::NAN));

        assert_eq!(sample_hollow_minion_offset(0, 149), (-200, -51));
        assert_eq!(sample_hollow_minion_offset(150, 299), (50, 199));
        assert_eq!(sample_hollow_minion_offset(300, 449), (-200, -51));
        for r in 0..300u32 {
            let (ox, _) = sample_hollow_minion_offset(r, r);
            assert!((-200..=-51).contains(&ox) || (50..=199).contains(&ox));
        }

        let mut ring = SightPosRing::new();
        assert_eq!(ring.iter_recent().count(), 0);
        ring.push((1, 1, 0));
        ring.push((1, 1, 0));
        assert_eq!(ring.iter_recent().collect::<Vec<_>>(), vec![(1, 1, 0)]);
        for i in 2..=12 {
            ring.push((i, i, 0));
        }
        let recent: Vec<_> = ring.iter_recent().collect();
        assert_eq!(recent.len(), SIGHT_HISTORY_LEN);
        assert_eq!(recent[0], (12, 12, 0));
        assert_eq!(recent[9], (3, 3, 0));
        ring.clear();
        assert_eq!(ring.iter_recent().count(), 0);
    }

    #[test]
    fn raid_healer_threshold_boundary_and_invalid_inputs() {
        assert!(raid_healer_should_heal(49.9, 100.0));
        assert!(raid_healer_should_heal(1.0, 1000.0));
        assert!(!raid_healer_should_heal(50.0, 100.0));
        assert!(!raid_healer_should_heal(80.0, 100.0));
        assert!(!raid_healer_should_heal(0.0, 100.0));
        assert!(!raid_healer_should_heal(-10.0, 100.0));
        assert!(!raid_healer_should_heal(10.0, 0.0));
        assert!(!raid_healer_should_heal(f64::NAN, 100.0));
        assert!(!raid_healer_should_heal(10.0, f64::INFINITY));
    }
}
