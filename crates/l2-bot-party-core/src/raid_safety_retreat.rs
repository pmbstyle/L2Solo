//! Pure-safe Rust domain kernels for L2Solo bot raid safety, retreat planning,
//! summoner tactics, and companion navigation recovery.
//!
//! Zero external dependencies, zero `napi` dependencies, deterministic across
//! platforms, and safe for `worker_threads`.

use std::cmp::Ordering;
use std::collections::HashSet;

use crate::{f64_cmp_asc, f64_cmp_desc, js_max, js_min, js_round};

#[inline]
fn f64_key(v: f64) -> u64 {
    if v == 0.0 {
        0.0_f64.to_bits()
    } else {
        v.to_bits()
    }
}

#[inline]
fn is_valid_pos_int(v: f64) -> bool {
    v.is_finite() && v.fract() == 0.0 && v > 0.0
}

#[inline]
fn clean_zero(v: f64) -> f64 {
    if v == 0.0 {
        0.0
    } else {
        v
    }
}

// ===========================================================================
// 1. BotRaidSafety (`bot_raid_safety_*`)
// ===========================================================================

pub const RAID_SAFETY_DEFAULT_RETREAT_DISTANCE: f64 = 1100.0;
pub const RAID_DISENGAGE_GRACE_MS: f64 = 15000.0;
pub const RAID_REJOIN_WINDOW_MS: f64 = 30000.0;
pub const RAID_TANK_OPENING_GRACE_MS: f64 = 6000.0;
pub const RAID_OPENER_MIN_HP_RATIO: f64 = 0.55;
pub const RAID_PULL_RADIUS: f64 = 900.0;
pub const RAID_RETREAT_SAFE_DISTANCE: f64 = 1800.0;
pub const RAID_PULL_MAX_Z_DELTA: f64 = 400.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RaidSafetyConstants {
    pub default_retreat_distance: f64,
    pub raid_disengage_grace_ms: f64,
    pub raid_rejoin_window_ms: f64,
    pub raid_tank_opening_grace_ms: f64,
    pub raid_opener_min_hp_ratio: f64,
    pub raid_pull_radius: f64,
    pub raid_retreat_safe_distance: f64,
}

pub fn raid_safety_constants() -> RaidSafetyConstants {
    RaidSafetyConstants {
        default_retreat_distance: RAID_SAFETY_DEFAULT_RETREAT_DISTANCE,
        raid_disengage_grace_ms: RAID_DISENGAGE_GRACE_MS,
        raid_rejoin_window_ms: RAID_REJOIN_WINDOW_MS,
        raid_tank_opening_grace_ms: RAID_TANK_OPENING_GRACE_MS,
        raid_opener_min_hp_ratio: RAID_OPENER_MIN_HP_RATIO,
        raid_pull_radius: RAID_PULL_RADIUS,
        raid_retreat_safe_distance: RAID_RETREAT_SAFE_DISTANCE,
    }
}

#[inline]
pub fn is_raid_boss(
    fetch_is_raid_boss: bool,
    model_raid_boss: bool,
    template_raid_boss: bool,
    kind: &str,
    template_kind: &str,
    model_template_kind: &str,
) -> bool {
    fetch_is_raid_boss
        || model_raid_boss
        || template_raid_boss
        || kind.eq_ignore_ascii_case("boss")
        || template_kind.eq_ignore_ascii_case("boss")
        || model_template_kind.eq_ignore_ascii_case("boss")
}

#[inline]
pub fn is_raid_minion(
    minion_boss_object_id: f64,
    minion_boss_template_id: f64,
    in_minion_template_set: bool,
) -> bool {
    minion_boss_object_id > 0.0 || minion_boss_template_id > 0.0 || in_minion_template_set
}

#[inline]
pub fn is_valid_clan_raid_objective(
    party_status: &str,
    encounter_status: &str,
    source_kind: &str,
    raid_boss_template_id: f64,
    npc_id: f64,
) -> bool {
    let tid = if raid_boss_template_id.is_finite() && raid_boss_template_id != 0.0 {
        raid_boss_template_id
    } else {
        npc_id
    };
    party_status == "hot" && encounter_status != "failed" && source_kind == "raid" && tid > 0.0
}

#[inline]
pub fn is_player_leader(has_leader: bool, party_companion: bool, account_id: &str) -> bool {
    has_leader && !party_companion && !account_id.starts_with("bot_")
}

#[inline]
pub fn belongs_to_raid(is_protected: bool, boss_id: Option<f64>, raid_boss_id: f64) -> bool {
    if !is_protected {
        return false;
    }
    match boss_id {
        Some(bid) if is_valid_pos_int(bid) => bid == raid_boss_id,
        _ => false,
    }
}

#[inline]
pub fn is_raid_opener_ready(hp: f64, max_hp: f64) -> bool {
    let hp_val = if hp.is_finite() && hp != 0.0 { hp } else { 0.0 };
    let raw_max = if max_hp.is_finite() && max_hp != 0.0 {
        max_hp
    } else if hp_val != 0.0 {
        hp_val
    } else {
        1.0
    };
    let denom = js_max(1.0, raw_max);
    (hp_val / denom) >= RAID_OPENER_MIN_HP_RATIO
}

#[derive(Debug, Clone, Copy)]
pub struct OpenerCandidate {
    pub is_tank: bool,
    pub has_heavy_armor: bool,
    pub hp: f64,
    pub max_hp: f64,
    pub p_def: f64,
    pub id: f64,
}

fn opener_score_tuple(c: &OpenerCandidate) -> [f64; 6] {
    let hp_val = if c.hp.is_finite() && c.hp != 0.0 {
        c.hp
    } else {
        0.0
    };
    let raw_max = if c.max_hp.is_finite() && c.max_hp != 0.0 {
        c.max_hp
    } else if hp_val != 0.0 {
        hp_val
    } else {
        1.0
    };
    let denom = js_max(1.0, raw_max);
    let ratio = hp_val / denom;
    let ready = if ratio >= RAID_OPENER_MIN_HP_RATIO {
        1.0
    } else {
        0.0
    };
    let p_def = if c.p_def.is_finite() { c.p_def } else { 0.0 };
    let id = if c.id.is_finite() { c.id } else { 0.0 };
    [
        if c.is_tank { 1.0 } else { 0.0 },
        if c.has_heavy_armor { 1.0 } else { 0.0 },
        ready,
        p_def,
        ratio,
        -id,
    ]
}

pub fn select_raid_opener(candidates: &[OpenerCandidate]) -> Option<usize> {
    if candidates.is_empty() {
        return None;
    }
    let mut best_idx = 0usize;
    let mut best_score = opener_score_tuple(&candidates[0]);
    for (idx, cand) in candidates.iter().enumerate().skip(1) {
        let score = opener_score_tuple(cand);
        for i in 0..6 {
            let cmp = f64_cmp_desc(score[i], best_score[i]);
            if cmp != Ordering::Equal {
                if cmp == Ordering::Less {
                    best_idx = idx;
                    best_score = score;
                }
                break;
            }
        }
    }
    Some(best_idx)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecentHitCheck {
    pub valid: bool,
    pub hit_boss: bool,
}

#[inline]
pub fn check_recent_player_raid_hit(
    has_hit: bool,
    hit_at: f64,
    hit_target_id: f64,
    hit_boss_id: f64,
    now: f64,
) -> RecentHitCheck {
    if !has_hit || (now - hit_at) > RAID_DISENGAGE_GRACE_MS {
        return RecentHitCheck {
            valid: false,
            hit_boss: false,
        };
    }
    RecentHitCheck {
        valid: true,
        hit_boss: hit_target_id == hit_boss_id,
    }
}

#[derive(Debug, Clone, Copy)]
pub struct PartyActivityMemberIn {
    pub actor_id: f64,
    pub is_leader: bool,
    pub hits: bool,
    pub casts: bool,
    pub combats: bool,
    pub combat_target_id: Option<f64>,
}

#[derive(Debug, Clone, Copy)]
pub struct PartyActivityEntityIn {
    pub id: f64,
    pub dest_id: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PartyActivityOut {
    pub active: bool,
    pub boss_victim_id: Option<f64>,
}

pub fn party_raid_activity(
    raid_boss_id: f64,
    members: &[PartyActivityMemberIn],
    entities: &[PartyActivityEntityIn],
) -> PartyActivityOut {
    let mut member_ids = HashSet::with_capacity(members.len());
    for m in members {
        if is_valid_pos_int(m.actor_id) {
            member_ids.insert(f64_key(m.actor_id));
        }
    }
    if member_ids.is_empty() {
        return PartyActivityOut {
            active: false,
            boss_victim_id: None,
        };
    }

    let mut boss_victim_id: Option<f64> = None;
    let mut any_entity_targeting_member = false;
    let mut entity_ids = HashSet::with_capacity(entities.len());

    for e in entities {
        if is_valid_pos_int(e.id) {
            entity_ids.insert(f64_key(e.id));
            if e.id == raid_boss_id
                && boss_victim_id.is_none()
                && e.dest_id.is_finite()
                && member_ids.contains(&f64_key(e.dest_id))
            {
                boss_victim_id = Some(e.dest_id);
            }
        }
        if e.dest_id.is_finite() && member_ids.contains(&f64_key(e.dest_id)) {
            any_entity_targeting_member = true;
        }
    }

    if boss_victim_id.is_some() || any_entity_targeting_member {
        return PartyActivityOut {
            active: true,
            boss_victim_id,
        };
    }

    let active = members.iter().any(|m| {
        if !(m.is_leader || m.hits || m.casts || m.combats) {
            return false;
        }
        match m.combat_target_id {
            Some(tid) if tid.is_finite() => entity_ids.contains(&f64_key(tid)),
            _ => false,
        }
    });

    PartyActivityOut {
        active,
        boss_victim_id,
    }
}

#[allow(clippy::too_many_arguments)]
#[inline]
pub fn can_start_player_raid_pull_geometry(
    pull_mode: &str,
    blocked_boss_id: Option<f64>,
    boss_id: Option<f64>,
    has_pull_target: bool,
    pull_type: &str,
    origin_x: f64,
    origin_y: f64,
    origin_z: f64,
    boss_x: f64,
    boss_y: f64,
    boss_z: f64,
) -> bool {
    if pull_mode == "off" {
        return false;
    }
    if let (Some(blocked), Some(bid)) = (blocked_boss_id, boss_id) {
        if blocked == bid {
            return false;
        }
    }
    if has_pull_target && pull_type != "raid" {
        return false;
    }
    let dist_xy = (origin_x - boss_x).hypot(origin_y - boss_y);
    let dz = (origin_z - boss_z).abs();
    !(dist_xy > RAID_PULL_RADIUS) && !(dz > RAID_PULL_MAX_Z_DELTA)
}

#[allow(clippy::too_many_arguments)]
#[inline]
pub fn should_clear_disengaged_raid(
    now: f64,
    last_active_at: f64,
    pull_mode: &str,
    boss_alive: bool,
    leader_online: bool,
    leader_x: f64,
    leader_y: f64,
    leader_z: f64,
    boss_x: f64,
    boss_y: f64,
    boss_z: f64,
) -> bool {
    if (now - last_active_at) > RAID_REJOIN_WINDOW_MS
        || pull_mode == "off"
        || !boss_alive
        || !leader_online
    {
        return true;
    }
    let dx = leader_x - boss_x;
    let dy = leader_y - boss_y;
    let dz = leader_z - boss_z;
    let dist_3d = (dx * dx + dy * dy + dz * dz).sqrt();
    dist_3d > RAID_RETREAT_SAFE_DISTANCE
}

#[derive(Debug, Clone, Copy)]
pub struct RaidTankSyncMemberIn {
    pub id: f64,
    pub is_leader: bool,
    pub is_tank: bool,
    pub above_raid_threshold: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RaidTankSyncOut {
    pub new_main_tank_id: Option<f64>,
    pub set_retreat: bool,
}

pub fn sync_raid_tank(
    main_tank_id: f64,
    boss_victim_id: f64,
    members: &[RaidTankSyncMemberIn],
) -> RaidTankSyncOut {
    let tank = members
        .iter()
        .find(|m| is_valid_pos_int(m.id) && m.id == main_tank_id);
    if let Some(t) = tank {
        if t.is_tank {
            return RaidTankSyncOut {
                new_main_tank_id: None,
                set_retreat: false,
            };
        }
    }

    let replacement = members.iter().find(|m| {
        !m.is_leader
            && is_valid_pos_int(m.id)
            && m.id == boss_victim_id
            && m.is_tank
            && !m.above_raid_threshold
    });

    if let Some(rep) = replacement {
        RaidTankSyncOut {
            new_main_tank_id: Some(rep.id),
            set_retreat: false,
        }
    } else if tank.is_none() {
        RaidTankSyncOut {
            new_main_tank_id: None,
            set_retreat: true,
        }
    } else {
        RaidTankSyncOut {
            new_main_tank_id: None,
            set_retreat: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RaidPhaseStepIn {
    pub phase: String,
    pub raid_boss_id: f64,
    pub opener_id: Option<f64>,
    pub main_tank_id: Option<f64>,
    pub last_active_at: f64,
    pub tank_opening_since: Option<f64>,
    pub raid_opened_boss_id: Option<f64>,
    pub now: f64,
    pub selected_matches: bool,
    pub pull_mode: String,
    pub active_combat: bool,
    pub active_at: Option<f64>,
    pub boss_victim_id: Option<f64>,
    pub last_hit_is_boss: bool,
    pub last_hit_at: Option<f64>,
    pub opener_still_available: bool,
    pub leader_is_tank: bool,
    pub leader_id: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RaidPhaseStepOut {
    pub action: String, // "keep", "cancel_opening", "disengage"
    pub phase: String,
    pub opener_id: Option<f64>,
    pub main_tank_id: Option<f64>,
    pub last_active_at: f64,
    pub tank_opening_since: Option<f64>,
    pub raid_opened_boss_id: Option<f64>,
    pub need_replace_opener: bool,
    pub need_sync_tank: bool,
}

pub fn step_raid_phase_pre_tank(input: &RaidPhaseStepIn) -> RaidPhaseStepOut {
    let phase = input.phase.clone();
    let opener_id = input.opener_id;
    let mut main_tank_id = input.main_tank_id;
    let mut need_replace_opener = false;

    if phase == "opening" {
        if !input.active_combat && (!input.selected_matches || input.pull_mode == "off") {
            return RaidPhaseStepOut {
                action: "cancel_opening".to_string(),
                phase,
                opener_id,
                main_tank_id,
                last_active_at: input.last_active_at,
                tank_opening_since: input.tank_opening_since,
                raid_opened_boss_id: input.raid_opened_boss_id,
                need_replace_opener: false,
                need_sync_tank: false,
            };
        }
        if !input.opener_still_available && !input.active_combat {
            need_replace_opener = true;
        }
    }

    if phase == "retreat" {
        return RaidPhaseStepOut {
            action: "keep".to_string(),
            phase,
            opener_id,
            main_tank_id,
            last_active_at: input.last_active_at,
            tank_opening_since: input.tank_opening_since,
            raid_opened_boss_id: input.raid_opened_boss_id,
            need_replace_opener,
            need_sync_tank: false,
        };
    }

    if !need_replace_opener && main_tank_id.is_none() {
        main_tank_id = if input.leader_is_tank {
            input.leader_id
        } else {
            opener_id
        };
    }

    let need_sync_tank = phase == "combat" || input.active_combat;
    RaidPhaseStepOut {
        action: "keep".to_string(),
        phase,
        opener_id,
        main_tank_id,
        last_active_at: input.last_active_at,
        tank_opening_since: input.tank_opening_since,
        raid_opened_boss_id: input.raid_opened_boss_id,
        need_replace_opener,
        need_sync_tank,
    }
}

pub fn step_raid_phase_post_tank(input: &RaidPhaseStepIn) -> RaidPhaseStepOut {
    let mut phase = input.phase.clone();
    let mut last_active_at = input.last_active_at;
    let mut tank_opening_since = input.tank_opening_since;
    let mut raid_opened_boss_id = input.raid_opened_boss_id;

    if phase == "retreat" {
        return RaidPhaseStepOut {
            action: "keep".to_string(),
            phase,
            opener_id: input.opener_id,
            main_tank_id: input.main_tank_id,
            last_active_at,
            tank_opening_since,
            raid_opened_boss_id,
            need_replace_opener: false,
            need_sync_tank: false,
        };
    }

    if input.active_combat {
        let active_at = input.active_at.unwrap_or(input.now);
        last_active_at = if phase == "combat" {
            js_max(last_active_at, active_at)
        } else {
            active_at
        };
        phase = "combat".to_string();
        if input.boss_victim_id.is_some() && input.boss_victim_id == input.main_tank_id {
            raid_opened_boss_id = Some(input.raid_boss_id);
        } else if raid_opened_boss_id != Some(input.raid_boss_id) {
            if input.boss_victim_id.is_some()
                || (input.last_hit_at.is_some() && input.last_hit_is_boss)
            {
                if tank_opening_since.is_none() {
                    tank_opening_since = Some(input.now);
                }
            }
            if let Some(since) = tank_opening_since {
                if input.now - since >= RAID_TANK_OPENING_GRACE_MS {
                    raid_opened_boss_id = Some(input.raid_boss_id);
                }
            }
        }
    } else if input.selected_matches && phase == "opening" {
        last_active_at = input.now;
    } else if phase == "combat" && (input.now - last_active_at) > RAID_DISENGAGE_GRACE_MS {
        return RaidPhaseStepOut {
            action: "disengage".to_string(),
            phase,
            opener_id: input.opener_id,
            main_tank_id: input.main_tank_id,
            last_active_at,
            tank_opening_since,
            raid_opened_boss_id,
            need_replace_opener: false,
            need_sync_tank: false,
        };
    }

    RaidPhaseStepOut {
        action: "keep".to_string(),
        phase,
        opener_id: input.opener_id,
        main_tank_id: input.main_tank_id,
        last_active_at,
        tank_opening_since,
        raid_opened_boss_id,
        need_replace_opener: false,
        need_sync_tank: false,
    }
}

#[allow(clippy::too_many_arguments)]
#[inline]
pub fn can_engage_player_raid(
    is_command_party: bool,
    is_online_companion: bool,
    belongs_to_raid_flag: bool,
    phase: &str,
    actor_id: Option<f64>,
    main_tank_id: Option<f64>,
    opener_id: Option<f64>,
    target_id: Option<f64>,
    raid_boss_id: Option<f64>,
) -> bool {
    if is_command_party {
        return phase == "combat" && belongs_to_raid_flag;
    }
    if !is_online_companion || !belongs_to_raid_flag {
        return false;
    }
    if phase == "combat" {
        return true;
    }
    if phase != "opening" {
        return false;
    }
    let expected_opener = match main_tank_id {
        Some(v) if v != 0.0 => v,
        _ => match opener_id {
            Some(v) if v != 0.0 => v,
            _ => 0.0,
        },
    };
    let boss_id = match raid_boss_id {
        Some(v) if v != 0.0 => v,
        _ => 0.0,
    };
    match (actor_id, target_id) {
        (Some(aid), Some(tid)) => aid == expected_opener && tid == boss_id,
        _ => false,
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ClanRaidMinionIn {
    pub id: f64,
    pub heals: bool,
    pub sleeping: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClanRaidCombatPlanOut {
    pub ordered_indices: Vec<usize>,
    pub focus_index: Option<usize>,
    pub focus_minion_id: Option<f64>,
    pub control_indices: Vec<usize>,
}

pub fn plan_clan_raid_combat(
    boss_id: Option<f64>,
    prev_boss_id: Option<f64>,
    prev_focus_id: Option<f64>,
    minions: &[ClanRaidMinionIn],
) -> ClanRaidCombatPlanOut {
    let mut ordered: Vec<(usize, &ClanRaidMinionIn)> = minions.iter().enumerate().collect();
    ordered.sort_by(|a, b| {
        let aid = if is_valid_pos_int(a.1.id) { a.1.id } else { 0.0 };
        let bid = if is_valid_pos_int(b.1.id) { b.1.id } else { 0.0 };
        f64_cmp_asc(aid, bid)
    });

    let same_boss = boss_id.unwrap_or(0.0) == prev_boss_id.unwrap_or(0.0);
    let active_prev_focus = if same_boss {
        prev_focus_id.unwrap_or(0.0)
    } else {
        0.0
    };

    let focus_pos = ordered
        .iter()
        .position(|(_, m)| m.heals && !m.sleeping)
        .or_else(|| {
            ordered
                .iter()
                .position(|(_, m)| is_valid_pos_int(m.id) && m.id == active_prev_focus && !m.sleeping)
        })
        .or_else(|| ordered.iter().position(|(_, m)| !m.sleeping))
        .or_else(|| if ordered.len() == 1 { Some(0) } else { None });

    let focus_index = focus_pos.map(|p| ordered[p].0);
    let focus_minion_id = focus_pos.and_then(|p| {
        let id = ordered[p].1.id;
        if is_valid_pos_int(id) {
            Some(id)
        } else {
            None
        }
    });

    let ordered_indices: Vec<usize> = ordered.iter().map(|(i, _)| *i).collect();
    let control_indices: Vec<usize> = ordered
        .iter()
        .enumerate()
        .filter_map(|(pos, (idx, _))| {
            if Some(pos) != focus_pos {
                Some(*idx)
            } else {
                None
            }
        })
        .collect();

    ClanRaidCombatPlanOut {
        ordered_indices,
        focus_index,
        focus_minion_id,
        control_indices,
    }
}

#[inline]
pub fn retreat_resume_plan(
    current_plan: &str,
    is_companion: bool,
    has_leader: bool,
) -> Option<&'static str> {
    if current_plan == "fleeing" {
        return None;
    }
    if is_companion && has_leader {
        Some("following")
    } else if current_plan == "resting" {
        Some("resting")
    } else {
        Some("hunting")
    }
}

#[inline]
pub fn raid_retreat_distance(raw_distance: f64) -> f64 {
    let d = if raw_distance.is_finite() && raw_distance != 0.0 {
        raw_distance
    } else {
        RAID_SAFETY_DEFAULT_RETREAT_DISTANCE
    };
    js_max(100.0, d)
}

// ===========================================================================
// 2. BotRetreatPlanner (`bot_retreat_plan_*`)
// ===========================================================================

pub const RETREAT_DEFAULT_DISTANCE: f64 = 850.0;
pub const AGGRO_BUFFER: f64 = 120.0;
pub const SAME_FLOOR_Z_DELTA: f64 = 512.0;
pub const RETREAT_PATH_TOLERANCE: f64 = 64.0;
pub const CANDIDATE_ANGLES: [f64; 9] = [0.0, -30.0, 30.0, -60.0, 60.0, -90.0, 90.0, -120.0, 120.0];
pub const PARTY_CANDIDATE_ANGLES: [Option<f64>; 9] = [
    Some(0.0),
    Some(-45.0),
    Some(45.0),
    Some(-90.0),
    Some(90.0),
    Some(-135.0),
    Some(135.0),
    Some(180.0),
    None,
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point3D {
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vec2D {
    pub x: f64,
    pub y: f64,
}

#[inline]
pub fn distance_2d(ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    let dx = ax - bx;
    let dy = ay - by;
    (dx * dx + dy * dy).sqrt()
}

#[inline]
pub fn distance_to_segment(tx: f64, ty: f64, fx: f64, fy: f64, tox: f64, toy: f64) -> f64 {
    let dx = tox - fx;
    let dy = toy - fy;
    let length_squared = dx * dx + dy * dy;
    if length_squared <= 0.0 {
        return distance_2d(tx, ty, fx, fy);
    }
    let raw_proj = (((tx - fx) * dx) + ((ty - fy) * dy)) / length_squared;
    let projection = js_max(0.0, js_min(1.0, raw_proj));
    distance_2d(tx, ty, fx + dx * projection, fy + dy * projection)
}

pub fn distance_to_route(
    tx: f64,
    ty: f64,
    from: Point3D,
    to: Point3D,
    route: &[Point3D],
    low_lod_warp: bool,
) -> f64 {
    if low_lod_warp {
        return distance_2d(tx, ty, to.loc_x, to.loc_y);
    }
    if route.is_empty() {
        return f64::INFINITY;
    }
    let mut min_dist = distance_to_segment(tx, ty, from.loc_x, from.loc_y, route[0].loc_x, route[0].loc_y);
    for pair in route.windows(2) {
        let d = distance_to_segment(
            tx,
            ty,
            pair[0].loc_x,
            pair[0].loc_y,
            pair[1].loc_x,
            pair[1].loc_y,
        );
        min_dist = js_min(min_dist, d);
    }
    min_dist
}

#[inline]
pub fn away_vector(from: Point3D, threat: Point3D, preferred_point: Option<Point3D>) -> Vec2D {
    let mut x = from.loc_x - threat.loc_x;
    let mut y = from.loc_y - threat.loc_y;
    let mut magnitude = (x * x + y * y).sqrt();

    if magnitude < 1.0 {
        if let Some(pref) = preferred_point {
            x = pref.loc_x - threat.loc_x;
            y = pref.loc_y - threat.loc_y;
            magnitude = (x * x + y * y).sqrt();
        }
    }
    if magnitude < 1.0 {
        x = 1.0;
        y = 0.0;
        magnitude = 1.0;
    }
    Vec2D {
        x: x / magnitude,
        y: y / magnitude,
    }
}

#[inline]
pub fn rotate_vec(v: Vec2D, degrees: f64) -> Vec2D {
    let radians = degrees * std::f64::consts::PI / 180.0;
    let cos = radians.cos();
    let sin = radians.sin();
    Vec2D {
        x: v.x * cos - v.y * sin,
        y: v.x * sin + v.y * cos,
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RetreatPrepareIn {
    pub from: Point3D,
    pub threat: Point3D,
    pub preferred_point: Option<Point3D>,
    pub party_anchor: Option<Point3D>,
    pub raw_distance: f64,
    pub raw_party_radius: f64,
    pub raw_aggro_radius: f64,
    pub max_aggro_radius: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RetreatCandidateDest {
    pub angle: Option<f64>,
    pub angle_rank: u32,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RetreatPrepareOut {
    pub distance: f64,
    pub party_radius: f64,
    pub fixed_radius: Option<f64>,
    pub search_radius: f64,
    pub candidates: Vec<RetreatCandidateDest>,
}

pub fn prepare_retreat(input: &RetreatPrepareIn) -> RetreatPrepareOut {
    // Preserve `Number(options.distance || DEFAULT_RETREAT_DISTANCE)` exact behavior:
    // if raw_distance was 0 or NaN, JS `||` picks DEFAULT_RETREAT_DISTANCE.
    let dist_clean = if input.raw_distance == 0.0 || input.raw_distance.is_nan() {
        RETREAT_DEFAULT_DISTANCE
    } else {
        input.raw_distance
    };
    let distance = js_max(100.0, dist_clean);

    let pr_clean = if input.raw_party_radius == 0.0 || input.raw_party_radius.is_nan() {
        450.0
    } else {
        input.raw_party_radius
    };
    let party_radius = js_max(100.0, pr_clean);

    let fixed_radius = if input.raw_aggro_radius == 0.0 || input.raw_aggro_radius.is_nan() {
        None
    } else {
        Some(input.raw_aggro_radius)
    };

    let direction = away_vector(input.from, input.threat, input.preferred_point);
    let base_reach = if let Some(anchor) = input.party_anchor {
        distance_2d(input.from.loc_x, input.from.loc_y, anchor.loc_x, anchor.loc_y) + party_radius
    } else {
        distance
    };
    let search_radius = base_reach + fixed_radius.unwrap_or(input.max_aggro_radius) + AGGRO_BUFFER;

    let origin = input.party_anchor.unwrap_or(input.from);
    let mut candidates = Vec::with_capacity(9);

    if input.party_anchor.is_some() {
        for (rank, &angle) in PARTY_CANDIDATE_ANGLES.iter().enumerate() {
            let rotated = rotate_vec(direction, angle.unwrap_or(0.0));
            let step = if angle.is_none() {
                0.0
            } else {
                js_min(distance, party_radius)
            };
            candidates.push(RetreatCandidateDest {
                angle,
                angle_rank: rank as u32,
                loc_x: clean_zero(js_round(origin.loc_x + rotated.x * step)),
                loc_y: clean_zero(js_round(origin.loc_y + rotated.y * step)),
                loc_z: input.from.loc_z,
            });
        }
    } else {
        for (rank, &angle) in CANDIDATE_ANGLES.iter().enumerate() {
            let rotated = rotate_vec(direction, angle);
            candidates.push(RetreatCandidateDest {
                angle: Some(angle),
                angle_rank: rank as u32,
                loc_x: clean_zero(js_round(origin.loc_x + rotated.x * distance)),
                loc_y: clean_zero(js_round(origin.loc_y + rotated.y * distance)),
                loc_z: input.from.loc_z,
            });
        }
    }

    RetreatPrepareOut {
        distance,
        party_radius,
        fixed_radius,
        search_radius,
        candidates,
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RetreatHazardIn {
    pub loc_x: f64,
    pub loc_y: f64,
    pub aggro_radius: f64,
}

#[derive(Debug, Clone)]
pub struct RetreatCandidateEvalIn {
    pub angle: Option<f64>,
    pub angle_rank: u32,
    pub from: Point3D,
    pub threat: Point3D,
    pub requested_to: Point3D,
    pub to: Point3D,
    pub route: Vec<Point3D>,
    pub route_usable: bool,
    pub low_lod_warp: bool,
    pub route_strategy: Option<String>,
    pub party_anchor: Option<Point3D>,
    pub party_radius: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RetreatCandidateEvalOut {
    pub angle: Option<f64>,
    pub angle_rank: u32,
    pub requested_to: Point3D,
    pub to: Point3D,
    pub route_usable: bool,
    pub route_strategy: Option<String>,
    pub new_aggro_count: u32,
    pub endpoint_aggro_count: u32,
    pub buffer_intrusion_count: u32,
    pub approaching_hazard_count: u32,
    pub minimum_endpoint_clearance: f64,
    pub minimum_endpoint_clearance_rounded: Option<f64>,
    pub threat_distance: f64,
    pub minimum_threat_distance: f64,
    pub moves_away: bool,
    pub party_movement_allowed: Option<bool>,
    pub safe: bool,
}

pub fn evaluate_retreat_candidate(
    input: &RetreatCandidateEvalIn,
    hazards: &[RetreatHazardIn],
) -> RetreatCandidateEvalOut {
    let mut new_aggro_count = 0u32;
    let mut endpoint_aggro_count = 0u32;
    let mut buffer_intrusion_count = 0u32;
    let mut approaching_hazard_count = 0u32;
    let mut minimum_endpoint_clearance = f64::INFINITY;

    for h in hazards {
        let start_dist = distance_2d(input.from.loc_x, input.from.loc_y, h.loc_x, h.loc_y);
        let end_dist = distance_2d(input.to.loc_x, input.to.loc_y, h.loc_x, h.loc_y);
        let route_dist = distance_to_route(
            h.loc_x,
            h.loc_y,
            input.from,
            input.to,
            &input.route,
            input.low_lod_warp,
        );

        if start_dist > h.aggro_radius && route_dist <= h.aggro_radius {
            new_aggro_count += 1;
        }
        if end_dist <= h.aggro_radius {
            endpoint_aggro_count += 1;
        }
        if start_dist > h.aggro_radius + AGGRO_BUFFER && route_dist <= h.aggro_radius + AGGRO_BUFFER
        {
            buffer_intrusion_count += 1;
        }
        if end_dist + AGGRO_BUFFER < start_dist {
            approaching_hazard_count += 1;
        }
        minimum_endpoint_clearance = js_min(minimum_endpoint_clearance, end_dist);
    }

    let initial_threat_distance =
        distance_2d(input.from.loc_x, input.from.loc_y, input.threat.loc_x, input.threat.loc_y);
    let threat_distance =
        distance_2d(input.to.loc_x, input.to.loc_y, input.threat.loc_x, input.threat.loc_y);
    let minimum_threat_distance = distance_to_route(
        input.threat.loc_x,
        input.threat.loc_y,
        input.from,
        input.to,
        &input.route,
        input.low_lod_warp,
    );

    let moves_away = threat_distance > initial_threat_distance
        && minimum_threat_distance >= initial_threat_distance - RETREAT_PATH_TOLERANCE;

    let mut safe = moves_away
        && input.route_usable
        && new_aggro_count == 0
        && endpoint_aggro_count == 0
        && buffer_intrusion_count == 0;

    let party_movement_allowed = if let Some(anchor) = input.party_anchor {
        let route_limit = js_max(
            input.party_radius,
            distance_2d(input.from.loc_x, input.from.loc_y, anchor.loc_x, anchor.loc_y),
        ) + RETREAT_PATH_TOLERANCE;

        let allowed = input.route_usable
            && !input.low_lod_warp
            && distance_2d(input.to.loc_x, input.to.loc_y, anchor.loc_x, anchor.loc_y)
                <= input.party_radius + 1.0
            && distance_2d(input.to.loc_x, input.to.loc_y, input.from.loc_x, input.from.loc_y)
                >= 32.0
            && distance_2d(input.to.loc_x, input.to.loc_y, anchor.loc_x, anchor.loc_y)
                <= route_limit
            && input
                .route
                .iter()
                .all(|wp| distance_2d(wp.loc_x, wp.loc_y, anchor.loc_x, anchor.loc_y) <= route_limit)
            && new_aggro_count == 0;
        safe = safe && allowed;
        Some(allowed)
    } else {
        None
    };

    let minimum_endpoint_clearance_rounded = if minimum_endpoint_clearance.is_finite() {
        Some(clean_zero(js_round(minimum_endpoint_clearance)))
    } else {
        None
    };

    RetreatCandidateEvalOut {
        angle: input.angle,
        angle_rank: input.angle_rank,
        requested_to: input.requested_to,
        to: input.to,
        route_usable: input.route_usable,
        route_strategy: input.route_strategy.clone(),
        new_aggro_count,
        endpoint_aggro_count,
        buffer_intrusion_count,
        approaching_hazard_count,
        minimum_endpoint_clearance,
        minimum_endpoint_clearance_rounded,
        threat_distance,
        minimum_threat_distance,
        moves_away,
        party_movement_allowed,
        safe,
    }
}

pub fn compare_retreat_candidates(
    first: &RetreatCandidateEvalOut,
    second: &RetreatCandidateEvalOut,
    has_party_anchor: bool,
) -> Ordering {
    if has_party_anchor {
        let cmp = second
            .party_movement_allowed
            .unwrap_or(false)
            .cmp(&first.party_movement_allowed.unwrap_or(false));
        if cmp != Ordering::Equal {
            return cmp;
        }
    }
    second
        .moves_away
        .cmp(&first.moves_away)
        .then_with(|| second.route_usable.cmp(&first.route_usable))
        .then_with(|| first.new_aggro_count.cmp(&second.new_aggro_count))
        .then_with(|| first.endpoint_aggro_count.cmp(&second.endpoint_aggro_count))
        .then_with(|| first.buffer_intrusion_count.cmp(&second.buffer_intrusion_count))
        .then_with(|| {
            first
                .approaching_hazard_count
                .cmp(&second.approaching_hazard_count)
        })
        .then_with(|| first.angle_rank.cmp(&second.angle_rank))
        .then_with(|| {
            f64_cmp_desc(
                first.minimum_endpoint_clearance,
                second.minimum_endpoint_clearance,
            )
        })
        .then_with(|| f64_cmp_desc(first.threat_distance, second.threat_distance))
}

pub fn sort_retreat_candidates(
    candidates: &mut [RetreatCandidateEvalOut],
    has_party_anchor: bool,
) {
    candidates.sort_by(|a, b| compare_retreat_candidates(a, b, has_party_anchor));
}

// ===========================================================================
// 3. SummonerTactics (`bot_summoner_tactics_*`)
// ===========================================================================

pub const PET_BUFF_IDS: [i32; 8] = [1139, 1140, 1141, 1144, 1145, 1146, 1299, 1301];
pub const CORPSE_REMEMBER_WINDOW_MS: f64 = 15000.0;

#[derive(Debug, Clone)]
pub struct SummonSkillCandidateIn {
    pub passive: bool,
    pub skill_type: String,
    pub target_kind: String,
    pub summon_npc_id: f64,
    pub summon_is_cubic: bool,
    pub self_id: f64,
    pub level: f64,
    pub consumed_mp: f64,
    pub can_use: bool,
}

#[inline]
pub fn is_summon_skill(
    passive: bool,
    skill_type: &str,
    target_kind: &str,
    summon_npc_id: f64,
    summon_is_cubic: bool,
    expected_summon_type: &str,
) -> bool {
    !passive
        && skill_type == expected_summon_type
        && target_kind == "self"
        && summon_npc_id > 10.0
        && !summon_is_cubic
}

#[inline]
pub fn is_corpse_summon_skill(
    passive: bool,
    skill_type: &str,
    target_kind: &str,
    summon_npc_id: f64,
    summon_is_cubic: bool,
    expected_summon_type: &str,
) -> bool {
    !passive
        && skill_type == expected_summon_type
        && target_kind == "corpse_mob"
        && summon_npc_id > 10.0
        && !summon_is_cubic
}

fn select_matching_summon_skill(
    skills: &[SummonSkillCandidateIn],
    actor_mp: f64,
    expected_summon_type: &str,
    want_corpse: bool,
) -> Option<usize> {
    let mut best: Option<(usize, f64, f64)> = None;
    for (idx, s) in skills.iter().enumerate() {
        let matches = if want_corpse {
            is_corpse_summon_skill(
                s.passive,
                &s.skill_type,
                &s.target_kind,
                s.summon_npc_id,
                s.summon_is_cubic,
                expected_summon_type,
            )
        } else {
            is_summon_skill(
                s.passive,
                &s.skill_type,
                &s.target_kind,
                s.summon_npc_id,
                s.summon_is_cubic,
                expected_summon_type,
            )
        };
        if !matches || !s.can_use || !(s.consumed_mp <= actor_mp) {
            continue;
        }
        let sid = if s.self_id.is_finite() { s.self_id } else { 0.0 };
        let lvl = if s.level.is_finite() { s.level } else { 0.0 };
        match best {
            None => best = Some((idx, sid, lvl)),
            Some((_, best_sid, best_lvl)) => {
                let cmp = f64_cmp_desc(sid, best_sid).then_with(|| f64_cmp_desc(lvl, best_lvl));
                if cmp == Ordering::Less {
                    best = Some((idx, sid, lvl));
                }
            }
        }
    }
    best.map(|(idx, _, _)| idx)
}

pub fn select_summon_skill(
    skills: &[SummonSkillCandidateIn],
    actor_mp: f64,
    expected_summon_type: &str,
) -> Option<usize> {
    select_matching_summon_skill(skills, actor_mp, expected_summon_type, false)
}

pub fn select_corpse_summon_skill(
    skills: &[SummonSkillCandidateIn],
    actor_mp: f64,
    expected_summon_type: &str,
) -> Option<usize> {
    select_matching_summon_skill(skills, actor_mp, expected_summon_type, true)
}

#[derive(Debug, Clone)]
pub struct PetEffectIn {
    pub id: f64,
    pub key: String,
    pub effect_type: String,
    pub stack_family: String,
    pub stack_order: f64,
}

#[derive(Debug, Clone)]
pub struct PetBuffSkillIn {
    pub target_kind: String,
    pub self_id: f64,
    pub level: f64,
    pub consumed_mp: f64,
    pub can_use: bool,
    pub semantic_effect: String,
    pub stack_family: String,
    pub stack_order: f64,
}

pub fn is_effect_active(
    skill_id: f64,
    semantic_effect: &str,
    stack_family: &str,
    desired_stack_order: f64,
    effects: &[PetEffectIn],
) -> bool {
    effects.iter().any(|eff| {
        if eff.id == skill_id || (!semantic_effect.is_empty() && eff.key == semantic_effect) {
            return true;
        }
        if stack_family.is_empty()
            || eff.effect_type == "debuff"
            || eff.stack_family != stack_family
            || !desired_stack_order.is_finite()
        {
            return false;
        }
        eff.stack_order >= desired_stack_order
    })
}

pub fn select_pet_buff(
    skills: &[PetBuffSkillIn],
    effects: &[PetEffectIn],
    actor_mp: f64,
) -> Option<usize> {
    let mut best: Option<(usize, f64)> = None;
    for (idx, s) in skills.iter().enumerate() {
        if s.target_kind != "pet" || !s.can_use || !(s.consumed_mp <= actor_mp) {
            continue;
        }
        let sid_i32 = s.self_id as i32;
        if s.self_id.fract() != 0.0 || !PET_BUFF_IDS.contains(&sid_i32) {
            continue;
        }
        if is_effect_active(
            s.self_id,
            &s.semantic_effect,
            &s.stack_family,
            s.stack_order,
            effects,
        ) {
            continue;
        }
        let lvl = if s.level.is_finite() { s.level } else { 0.0 };
        match best {
            None => best = Some((idx, lvl)),
            Some((_, best_lvl)) => {
                if f64_cmp_desc(lvl, best_lvl) == Ordering::Less {
                    best = Some((idx, lvl));
                }
            }
        }
    }
    best.map(|(idx, _)| idx)
}

pub fn corpse_candidate_ids(
    current_id: f64,
    remembered_id: f64,
    remembered_at: f64,
    now: f64,
) -> Vec<f64> {
    let mut out = Vec::with_capacity(2);
    if current_id > 0.0 {
        out.push(current_id);
    }
    if remembered_at > 0.0 && (now - remembered_at) <= CORPSE_REMEMBER_WINDOW_MS && remembered_id > 0.0 {
        if !out.iter().any(|&v| v == remembered_id) {
            out.push(remembered_id);
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoSummonDecision {
    pub handled: bool,
    pub reason: &'static str,
}

pub fn decide_no_summon(
    is_necromancer: bool,
    has_corpse_skill: bool,
    has_summon_skill: bool,
    strikes_alone: bool,
) -> NoSummonDecision {
    if has_corpse_skill {
        return NoSummonDecision {
            handled: true,
            reason: "summon_corpse",
        };
    }
    if is_necromancer {
        return NoSummonDecision {
            handled: false,
            reason: "corpse_unavailable",
        };
    }
    if !has_summon_skill {
        return NoSummonDecision {
            handled: false,
            reason: "summon_unavailable",
        };
    }
    if strikes_alone {
        return NoSummonDecision {
            handled: false,
            reason: "strikes_alone",
        };
    }
    NoSummonDecision {
        handled: true,
        reason: "summon_servitor",
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WithSummonDecision {
    pub handled: bool,
    pub reason: &'static str,
    pub ordered: bool,
    pub need_follow: bool,
}

pub fn decide_with_summon(
    has_heal_skill: bool,
    heal_is_pet_heal: bool,
    has_target: bool,
    target_id: f64,
    control_mode: &str,
    attack_target_id: f64,
    has_buff_skill: bool,
) -> WithSummonDecision {
    if has_heal_skill {
        return WithSummonDecision {
            handled: true,
            reason: if heal_is_pet_heal {
                "heal_summon"
            } else {
                "buff_summon"
            },
            ordered: false,
            need_follow: false,
        };
    }
    if has_target {
        let ordered = control_mode != "attack" || attack_target_id != target_id;
        return WithSummonDecision {
            handled: false,
            reason: "summon_attacking",
            ordered,
            need_follow: false,
        };
    }
    if has_buff_skill {
        return WithSummonDecision {
            handled: true,
            reason: "buff_summon",
            ordered: false,
            need_follow: false,
        };
    }
    WithSummonDecision {
        handled: true,
        reason: "summon_follow",
        ordered: false,
        need_follow: control_mode != "follow",
    }
}

// ===========================================================================
// 4. CompanionNavigationRecovery (`bot_companion_nav_*`)
// ===========================================================================

pub const MAX_ROUTE_FAILURES: u32 = 3;
pub const BASE_RETRY_DELAY_MS: f64 = 1000.0;
pub const MAX_RETRY_DELAY_MS: f64 = 5000.0;
pub const TARGET_TOLERANCE: f64 = 96.0;
pub const DEFAULT_ARRIVAL_RADIUS: f64 = 240.0;
pub const INITIAL_ERRAND_PATH_MAX_NODES: u32 = 30000;
pub const RECOVERY_ERRAND_PATH_MAX_NODES: u32 = 120000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompanionNavConstants {
    pub max_route_failures: u32,
    pub base_retry_delay_ms: f64,
    pub max_retry_delay_ms: f64,
    pub target_tolerance: f64,
    pub default_arrival_radius: f64,
    pub initial_errand_path_max_nodes: u32,
    pub recovery_errand_path_max_nodes: u32,
}

pub fn companion_nav_constants() -> CompanionNavConstants {
    CompanionNavConstants {
        max_route_failures: MAX_ROUTE_FAILURES,
        base_retry_delay_ms: BASE_RETRY_DELAY_MS,
        max_retry_delay_ms: MAX_RETRY_DELAY_MS,
        target_tolerance: TARGET_TOLERANCE,
        default_arrival_radius: DEFAULT_ARRIVAL_RADIUS,
        initial_errand_path_max_nodes: INITIAL_ERRAND_PATH_MAX_NODES,
        recovery_errand_path_max_nodes: RECOVERY_ERRAND_PATH_MAX_NODES,
    }
}

#[inline]
pub fn same_target(ax: f64, ay: f64, az: f64, bx: f64, by: f64, bz: f64, tolerance: f64) -> bool {
    (ax - bx).abs() <= tolerance && (ay - by).abs() <= tolerance && (az - bz).abs() <= tolerance
}

pub fn target_key(kind: &str, actor_id: f64, loc_x: f64, loc_y: f64, loc_z: f64) -> String {
    let k = if kind.is_empty() { "companion" } else { kind };
    let aid = clean_zero(if actor_id.is_finite() { actor_id } else { 0.0 });
    let x = clean_zero(js_round(if loc_x.is_finite() { loc_x } else { 0.0 }));
    let y = clean_zero(js_round(if loc_y.is_finite() { loc_y } else { 0.0 }));
    let z = clean_zero(js_round(if loc_z.is_finite() { loc_z } else { 0.0 }));
    format!("{k}:{aid}:{x}:{y}:{z}")
}

#[inline]
pub fn normalize_head(head: f64) -> Option<f64> {
    if !head.is_finite() {
        return None;
    }
    let rem = ((head % 65536.0) + 65536.0) % 65536.0;
    Some(clean_zero(rem))
}

#[inline]
pub fn is_transient_nav_error(error: &str) -> bool {
    matches!(
        error,
        "QUEUE_FULL" | "PATH_TIMEOUT" | "PATH_PREEMPTED" | "WORKER_EXIT" | "POOL_SHUTDOWN"
    )
}

#[derive(Debug, Clone)]
pub struct MovePlanIn {
    pub kind: String,
    pub target_actor_id: f64,
    pub target: Point3D,
    pub prev_key: Option<String>,
    pub prev_failures: u32,
    pub prev_last_failure_at: f64,
    pub prev_retry_at: f64,
    pub prev_last_attempt_at: f64,
    pub now: f64,
    pub bot_id: f64,
    pub diag_route_usable: Option<bool>,
    pub diag_at: f64,
    pub diag_requested_to: Option<Point3D>,
    pub diag_error: String,
    pub pending_requested_to: Option<Point3D>,
    pub has_move_timer: bool,
    pub bot_in_motion: bool,
    pub bot_towards: bool,
    pub raw_arrival_radius: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MovePlanOut {
    pub key: String,
    pub failures: u32,
    pub last_failure_at: f64,
    pub retry_at: f64,
    pub last_attempt_at: f64,
    pub status: String, // "waiting" | "exhausted" | "moving" | "started"
    pub reason: Option<String>,
    pub clear_town_route_plan: bool,
    pub used_current_failure_as_diagnostic: bool,
    pub force_repath: bool,
    pub arrival_radius: f64,
    pub path_max_nodes: u32,
}

pub fn plan_companion_move(input: &MovePlanIn) -> MovePlanOut {
    let key = target_key(
        &input.kind,
        input.target_actor_id,
        input.target.loc_x,
        input.target.loc_y,
        input.target.loc_z,
    );
    let same_state = input.prev_key.as_deref() == Some(key.as_str());
    let mut failures = if same_state { input.prev_failures } else { 0 };
    let mut last_failure_at = if same_state {
        input.prev_last_failure_at
    } else {
        0.0
    };
    let mut retry_at = if same_state { input.prev_retry_at } else { 0.0 };
    let mut last_attempt_at = if same_state {
        input.prev_last_attempt_at
    } else {
        0.0
    };

    let has_failed_diag = input.diag_route_usable == Some(false)
        && input.diag_at != 0.0
        && input.diag_at > last_failure_at
        && match input.diag_requested_to {
            Some(req) => same_target(
                req.loc_x,
                req.loc_y,
                req.loc_z,
                input.target.loc_x,
                input.target.loc_y,
                input.target.loc_z,
                TARGET_TOLERANCE,
            ),
            None => false,
        };

    let mut clear_town_route_plan = false;
    if has_failed_diag {
        last_failure_at = input.diag_at;
        if is_transient_nav_error(&input.diag_error) {
            let jitter = (input.bot_id % 1000.0).abs();
            retry_at = input.now + BASE_RETRY_DELAY_MS + jitter;
            return MovePlanOut {
                key,
                failures,
                last_failure_at,
                retry_at,
                last_attempt_at,
                status: "waiting".to_string(),
                reason: Some("budget_deferred".to_string()),
                clear_town_route_plan: false,
                used_current_failure_as_diagnostic: false,
                force_repath: false,
                arrival_radius: 0.0,
                path_max_nodes: 0,
            };
        }
        failures += 1;
        retry_at = input.now + js_min(MAX_RETRY_DELAY_MS, BASE_RETRY_DELAY_MS * (failures as f64));
        clear_town_route_plan = true;
    }

    if failures >= MAX_ROUTE_FAILURES {
        return MovePlanOut {
            key,
            failures,
            last_failure_at,
            retry_at,
            last_attempt_at,
            status: "exhausted".to_string(),
            reason: None,
            clear_town_route_plan,
            used_current_failure_as_diagnostic: has_failed_diag,
            force_repath: false,
            arrival_radius: 0.0,
            path_max_nodes: 0,
        };
    }

    if retry_at > input.now {
        return MovePlanOut {
            key,
            failures,
            last_failure_at,
            retry_at,
            last_attempt_at,
            status: "waiting".to_string(),
            reason: None,
            clear_town_route_plan,
            used_current_failure_as_diagnostic: false,
            force_repath: false,
            arrival_radius: 0.0,
            path_max_nodes: 0,
        };
    }

    let pending_matches = match input.pending_requested_to {
        Some(p) => same_target(
            p.loc_x,
            p.loc_y,
            p.loc_z,
            input.target.loc_x,
            input.target.loc_y,
            input.target.loc_z,
            TARGET_TOLERANCE,
        ),
        None => false,
    };
    if pending_matches || input.has_move_timer || input.bot_in_motion || input.bot_towards {
        return MovePlanOut {
            key,
            failures,
            last_failure_at,
            retry_at,
            last_attempt_at,
            status: "moving".to_string(),
            reason: None,
            clear_town_route_plan,
            used_current_failure_as_diagnostic: false,
            force_repath: false,
            arrival_radius: 0.0,
            path_max_nodes: 0,
        };
    }

    let force_repath = failures > 0;
    let arrival_radius = js_max(0.0, input.raw_arrival_radius);
    let path_max_nodes = if failures > 0 {
        RECOVERY_ERRAND_PATH_MAX_NODES
    } else {
        INITIAL_ERRAND_PATH_MAX_NODES
    };
    last_attempt_at = input.now;

    MovePlanOut {
        key,
        failures,
        last_failure_at,
        retry_at,
        last_attempt_at,
        status: "started".to_string(),
        reason: None,
        clear_town_route_plan,
        used_current_failure_as_diagnostic: false,
        force_repath,
        arrival_radius,
        path_max_nodes,
    }
}

// ===========================================================================
// Comprehensive Unit Tests
// ===========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raid_safety_entity_and_opener_selection() {
        assert!(is_raid_boss(true, false, false, "", "", ""));
        assert!(is_raid_boss(false, false, false, "", "Boss", ""));
        assert!(!is_raid_boss(false, false, false, "Monster", "Monster", ""));
        assert!(is_raid_minion(0.0, 0.0, true));
        assert!(!is_raid_minion(f64::NAN, 0.0, false));

        assert!(!is_raid_opener_ready(500.0, 1000.0));
        assert!(is_raid_opener_ready(550.0, 1000.0));

        // Tank with 50% HP beats healthy heavy DD because tank dimension ranks first.
        let candidates = [
            OpenerCandidate {
                is_tank: true,
                has_heavy_armor: true,
                hp: 500.0,
                max_hp: 1000.0,
                p_def: 500.0,
                id: 5100.0,
            },
            OpenerCandidate {
                is_tank: false,
                has_heavy_armor: true,
                hp: 1000.0,
                max_hp: 1000.0,
                p_def: 600.0,
                id: 5101.0,
            },
            OpenerCandidate {
                is_tank: false,
                has_heavy_armor: false,
                hp: 700.0,
                max_hp: 700.0,
                p_def: 200.0,
                id: 5102.0,
            },
        ];
        assert_eq!(select_raid_opener(&candidates), Some(0));
        assert_eq!(select_raid_opener(&candidates[1..]), Some(0));
        assert_eq!(select_raid_opener(&[]), None);

        // Tie-breaker: lower id wins.
        let tied = [
            OpenerCandidate {
                is_tank: true,
                has_heavy_armor: true,
                hp: 1000.0,
                max_hp: 1000.0,
                p_def: 500.0,
                id: 200.0,
            },
            OpenerCandidate {
                is_tank: true,
                has_heavy_armor: true,
                hp: 1000.0,
                max_hp: 1000.0,
                p_def: 500.0,
                id: 100.0,
            },
        ];
        assert_eq!(select_raid_opener(&tied), Some(1));
    }

    #[test]
    fn raid_safety_tank_sync_and_phase_transitions() {
        // Non-tank living holder does not force retreat when no replacement exists.
        let out_non_tank = sync_raid_tank(
            5101.0,
            5102.0,
            &[RaidTankSyncMemberIn {
                id: 5101.0,
                is_leader: false,
                is_tank: false,
                above_raid_threshold: false,
            }],
        );
        assert_eq!(
            out_non_tank,
            RaidTankSyncOut {
                new_main_tank_id: None,
                set_retreat: false
            }
        );

        // Missing tank with no replacement forces retreat.
        let out_missing = sync_raid_tank(5100.0, 5102.0, &[]);
        assert_eq!(
            out_missing,
            RaidTankSyncOut {
                new_main_tank_id: None,
                set_retreat: true
            }
        );

        // Tank replacement when boss targets another living tank.
        let out_replace = sync_raid_tank(
            5100.0,
            5105.0,
            &[RaidTankSyncMemberIn {
                id: 5105.0,
                is_leader: false,
                is_tank: true,
                above_raid_threshold: false,
            }],
        );
        assert_eq!(
            out_replace,
            RaidTankSyncOut {
                new_main_tank_id: Some(5105.0),
                set_retreat: false
            }
        );

        // Phase disengage after grace window.
        let disengage = step_raid_phase_post_tank(&RaidPhaseStepIn {
            phase: "combat".to_string(),
            raid_boss_id: 6001.0,
            opener_id: Some(5100.0),
            main_tank_id: Some(5100.0),
            last_active_at: 1000.0,
            tank_opening_since: None,
            raid_opened_boss_id: Some(6001.0),
            now: 17000.0,
            selected_matches: true,
            pull_mode: "auto".to_string(),
            active_combat: false,
            active_at: None,
            boss_victim_id: None,
            last_hit_is_boss: false,
            last_hit_at: None,
            opener_still_available: true,
            leader_is_tank: false,
            leader_id: Some(5001.0),
        });
        assert_eq!(disengage.action, "disengage");
    }

    #[test]
    fn raid_safety_clan_combat_plan_focus_and_sleep() {
        let minions = [
            ClanRaidMinionIn {
                id: 6008.0,
                heals: false,
                sleeping: false,
            },
            ClanRaidMinionIn {
                id: 6002.0,
                heals: false,
                sleeping: true,
            },
        ];
        let plan = plan_clan_raid_combat(Some(6001.0), Some(6001.0), Some(6002.0), &minions);
        assert_eq!(plan.ordered_indices, vec![1, 0]);
        assert_eq!(plan.focus_minion_id, Some(6008.0));
        assert_eq!(plan.control_indices, vec![1]);
    }

    #[test]
    fn retreat_planner_geometry_and_candidate_scoring() {
        let prep = prepare_retreat(&RetreatPrepareIn {
            from: Point3D {
                loc_x: 0.0,
                loc_y: 0.0,
                loc_z: 0.0,
            },
            threat: Point3D {
                loc_x: 100.0,
                loc_y: 0.0,
                loc_z: 0.0,
            },
            preferred_point: None,
            party_anchor: None,
            raw_distance: 0.0,
            raw_party_radius: 0.0,
            raw_aggro_radius: 0.0,
            max_aggro_radius: 1000.0,
        });
        assert_eq!(prep.distance, 850.0);
        assert_eq!(prep.candidates.len(), 9);
        assert_eq!(prep.candidates[0].loc_x, -850.0);
        assert_eq!(prep.candidates[0].loc_y, 0.0);

        // NaN clearance safety in sorting (never panics).
        let c1 = evaluate_retreat_candidate(
            &RetreatCandidateEvalIn {
                angle: Some(0.0),
                angle_rank: 0,
                from: Point3D {
                    loc_x: 0.0,
                    loc_y: 0.0,
                    loc_z: 0.0,
                },
                threat: Point3D {
                    loc_x: 100.0,
                    loc_y: 0.0,
                    loc_z: 0.0,
                },
                requested_to: Point3D {
                    loc_x: -850.0,
                    loc_y: 0.0,
                    loc_z: 0.0,
                },
                to: Point3D {
                    loc_x: -850.0,
                    loc_y: 0.0,
                    loc_z: 0.0,
                },
                route: vec![Point3D {
                    loc_x: -850.0,
                    loc_y: 0.0,
                    loc_z: 0.0,
                }],
                route_usable: true,
                low_lod_warp: false,
                route_strategy: Some("direct".to_string()),
                party_anchor: None,
                party_radius: 450.0,
            },
            &[RetreatHazardIn {
                loc_x: -850.0,
                loc_y: 0.0,
                aggro_radius: 500.0,
            }],
        );
        assert!(!c1.safe);
        assert_eq!(c1.new_aggro_count, 1);
        assert_eq!(c1.endpoint_aggro_count, 1);

        let mut list = vec![
            c1.clone(),
            RetreatCandidateEvalOut {
                minimum_endpoint_clearance: f64::NAN,
                safe: true,
                new_aggro_count: 0,
                endpoint_aggro_count: 0,
                angle_rank: 1,
                ..c1
            },
        ];
        sort_retreat_candidates(&mut list, false);
        assert_eq!(list[0].angle_rank, 1);
    }

    #[test]
    fn summoner_tactics_buff_stack_and_decisions() {
        let buff_skills = [PetBuffSkillIn {
            target_kind: "pet".to_string(),
            self_id: 1140.0,
            level: 3.0,
            consumed_mp: 44.0,
            can_use: true,
            semantic_effect: "servitor_physical_shield".to_string(),
            stack_family: "pDef".to_string(),
            stack_order: 1.12,
        }];
        let stronger_party_effect = [PetEffectIn {
            id: 1009.0,
            key: "chant_of_shielding".to_string(),
            effect_type: "buff".to_string(),
            stack_family: "pDef".to_string(),
            stack_order: 1.15,
        }];
        assert_eq!(select_pet_buff(&buff_skills, &stronger_party_effect, 100.0), None);
        assert_eq!(select_pet_buff(&buff_skills, &[], 100.0), Some(0));
        assert_eq!(select_pet_buff(&buff_skills, &[], 10.0), None);

        let corpse_ids = corpse_candidate_ids(10.0, 20.0, 1000.0, 10000.0);
        assert_eq!(corpse_ids, vec![10.0, 20.0]);
        let expired = corpse_candidate_ids(0.0, 20.0, 1000.0, 20000.0);
        assert!(expired.is_empty());

        let dec = decide_with_summon(false, false, false, 0.0, "follow", 0.0, false);
        assert_eq!(
            dec,
            WithSummonDecision {
                handled: true,
                reason: "summon_follow",
                ordered: false,
                need_follow: false
            }
        );
    }

    #[test]
    fn companion_navigation_recovery_state_machine() {
        assert_eq!(target_key("", 0.0, -0.0, 10.5, 20.4), "companion:0:0:11:20");
        assert_eq!(normalize_head(-1.0), Some(65535.0));
        assert_eq!(normalize_head(f64::NAN), None);

        // Transient error defers without incrementing failure count.
        let deferred = plan_companion_move(&MovePlanIn {
            kind: "shopping".to_string(),
            target_actor_id: 42.0,
            target: Point3D {
                loc_x: 100.0,
                loc_y: 200.0,
                loc_z: -3000.0,
            },
            prev_key: None,
            prev_failures: 0,
            prev_last_failure_at: 0.0,
            prev_retry_at: 0.0,
            prev_last_attempt_at: 0.0,
            now: 5000.0,
            bot_id: 1234.0,
            diag_route_usable: Some(false),
            diag_at: 4999.0,
            diag_requested_to: Some(Point3D {
                loc_x: 100.0,
                loc_y: 200.0,
                loc_z: -3000.0,
            }),
            diag_error: "PATH_TIMEOUT".to_string(),
            pending_requested_to: None,
            has_move_timer: false,
            bot_in_motion: false,
            bot_towards: false,
            raw_arrival_radius: 240.0,
        });
        assert_eq!(deferred.status, "waiting");
        assert_eq!(deferred.reason.as_deref(), Some("budget_deferred"));
        assert_eq!(deferred.failures, 0);
        assert_eq!(deferred.retry_at, 6234.0);

        // Hard failure increments failures and clears townRoutePlan, then exhausts at 3.
        let exhausted = plan_companion_move(&MovePlanIn {
            kind: "shopping".to_string(),
            target_actor_id: 42.0,
            target: Point3D {
                loc_x: 100.0,
                loc_y: 200.0,
                loc_z: -3000.0,
            },
            prev_key: Some(deferred.key.clone()),
            prev_failures: 2,
            prev_last_failure_at: 4000.0,
            prev_retry_at: 0.0,
            prev_last_attempt_at: 0.0,
            now: 10000.0,
            bot_id: 1234.0,
            diag_route_usable: Some(false),
            diag_at: 9999.0,
            diag_requested_to: Some(Point3D {
                loc_x: 100.0,
                loc_y: 200.0,
                loc_z: -3000.0,
            }),
            diag_error: "NO_PATH".to_string(),
            pending_requested_to: None,
            has_move_timer: false,
            bot_in_motion: false,
            bot_towards: false,
            raw_arrival_radius: 240.0,
        });
        assert_eq!(exhausted.status, "exhausted");
        assert_eq!(exhausted.failures, 3);
        assert!(exhausted.clear_town_route_plan);
        assert!(exhausted.used_current_failure_as_diagnostic);
    }

    #[test]
    fn extra_coverage_raid_retreat_summon() {
        // Party raid activity & engage checks
        let activity = party_raid_activity(
            6001.0,
            &[PartyActivityMemberIn {
                actor_id: 5002.0,
                is_leader: false,
                hits: true,
                casts: false,
                combats: false,
                combat_target_id: Some(6001.0),
            }],
            &[PartyActivityEntityIn {
                id: 6001.0,
                dest_id: 5002.0,
            }],
        );
        assert!(activity.active);
        assert_eq!(activity.boss_victim_id, Some(5002.0));

        assert!(can_engage_player_raid(
            false,
            true,
            true,
            "opening",
            Some(5100.0),
            Some(5100.0),
            Some(5100.0),
            Some(6001.0),
            Some(6001.0),
        ));
        assert!(!can_engage_player_raid(
            false,
            true,
            true,
            "opening",
            Some(5101.0),
            Some(5100.0),
            Some(5100.0),
            Some(6001.0),
            Some(6001.0),
        ));

        assert!(can_start_player_raid_pull_geometry(
            "auto",
            None,
            Some(6001.0),
            false,
            "",
            0.0,
            0.0,
            0.0,
            800.0,
            0.0,
            100.0,
        ));
        assert!(!can_start_player_raid_pull_geometry(
            "off",
            None,
            Some(6001.0),
            false,
            "",
            0.0,
            0.0,
            0.0,
            100.0,
            0.0,
            0.0,
        ));

        assert!(!should_clear_disengaged_raid(
            20000.0,
            1000.0,
            "auto",
            true,
            true,
            0.0,
            0.0,
            0.0,
            1000.0,
            0.0,
            0.0,
        ));
        assert!(should_clear_disengaged_raid(
            40000.0,
            1000.0,
            "auto",
            true,
            true,
            0.0,
            0.0,
            0.0,
            1000.0,
            0.0,
            0.0,
        ));

        // Distance to segment & party anchor retreat check
        assert!((distance_to_segment(0.0, 100.0, -100.0, 0.0, 100.0, 0.0) - 100.0).abs() < 1e-9);
        assert!((distance_to_segment(0.0, 100.0, 0.0, 0.0, 0.0, 0.0) - 100.0).abs() < 1e-9);

        let party_eval = evaluate_retreat_candidate(
            &RetreatCandidateEvalIn {
                angle: Some(0.0),
                angle_rank: 0,
                from: Point3D {
                    loc_x: 300.0,
                    loc_y: 0.0,
                    loc_z: 0.0,
                },
                threat: Point3D {
                    loc_x: 250.0,
                    loc_y: 0.0,
                    loc_z: 0.0,
                },
                requested_to: Point3D {
                    loc_x: 400.0,
                    loc_y: 0.0,
                    loc_z: 0.0,
                },
                to: Point3D {
                    loc_x: 400.0,
                    loc_y: 0.0,
                    loc_z: 0.0,
                },
                route: vec![
                    Point3D {
                        loc_x: 1500.0,
                        loc_y: 0.0,
                        loc_z: 0.0,
                    },
                    Point3D {
                        loc_x: 400.0,
                        loc_y: 0.0,
                        loc_z: 0.0,
                    },
                ],
                route_usable: true,
                low_lod_warp: false,
                route_strategy: None,
                party_anchor: Some(Point3D {
                    loc_x: 0.0,
                    loc_y: 0.0,
                    loc_z: 0.0,
                }),
                party_radius: 450.0,
            },
            &[],
        );
        assert_eq!(party_eval.party_movement_allowed, Some(false));
        assert!(!party_eval.safe);

        // Summon skill selection & no-summon decision
        let summon_idx = select_summon_skill(
            &[
                SummonSkillCandidateIn {
                    passive: false,
                    skill_type: "summon".to_string(),
                    target_kind: "self".to_string(),
                    summon_npc_id: 14111.0,
                    summon_is_cubic: false,
                    self_id: 1128.0,
                    level: 1.0,
                    consumed_mp: 50.0,
                    can_use: true,
                },
                SummonSkillCandidateIn {
                    passive: false,
                    skill_type: "summon".to_string(),
                    target_kind: "self".to_string(),
                    summon_npc_id: 14112.0,
                    summon_is_cubic: false,
                    self_id: 1276.0,
                    level: 2.0,
                    consumed_mp: 60.0,
                    can_use: true,
                },
            ],
            100.0,
            "summon",
        );
        assert_eq!(summon_idx, Some(1));
        assert_eq!(
            decide_no_summon(true, false, true, false),
            NoSummonDecision {
                handled: false,
                reason: "corpse_unavailable"
            }
        );
        assert_eq!(
            decide_no_summon(false, false, true, true),
            NoSummonDecision {
                handled: false,
                reason: "strikes_alone"
            }
        );
    }
}
