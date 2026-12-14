//! Pure-safe Rust domain kernels for L2Solo bot party pulling (`PartyPulling`),
//! raid combat coordination (`PartyRaidCombat`), and party threat awareness
//! (`PartyAwareness`).
//!
//! Zero external dependencies, zero `napi` dependencies, deterministic across
//! platforms, and safe for `worker_threads`.

use std::collections::{HashMap, HashSet};

use crate::{f64_cmp_asc, f64_cmp_desc, js_round};

// ============================================================================
// Shared Geometry & Formatting Helpers
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point2 {
    pub x: f64,
    pub y: f64,
}

#[inline]
fn clean_zero_nan(v: f64) -> f64 {
    if v.is_nan() {
        0.0
    } else {
        v
    }
}

#[inline]
pub fn dist3d(ax: f64, ay: f64, az: f64, bx: f64, by: f64, bz: f64) -> f64 {
    let dx = ax - bx;
    let dy = ay - by;
    let dz = clean_zero_nan(az) - clean_zero_nan(bz);
    ((dx * dx) + (dy * dy) + (dz * dz)).sqrt()
}

#[inline]
pub fn dist2d(ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    let dx = ax - bx;
    let dy = ay - by;
    ((dx * dx) + (dy * dy)).sqrt()
}

#[inline]
pub fn dist2d_or_zero(ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    let dx = clean_zero_nan(ax) - clean_zero_nan(bx);
    let dy = clean_zero_nan(ay) - clean_zero_nan(by);
    ((dx * dx) + (dy * dy)).sqrt()
}

#[inline]
fn hypot3(dx: f64, dy: f64, dz: f64) -> f64 {
    ((dx * dx) + (dy * dy) + (dz * dz)).sqrt()
}

#[inline]
fn js_num_str(x: f64) -> String {
    if !x.is_finite() {
        if x.is_nan() {
            return "NaN".to_string();
        }
        return if x.is_sign_negative() {
            "-Infinity".to_string()
        } else {
            "Infinity".to_string()
        };
    }
    if x == 0.0 {
        return "0".to_string();
    }
    if x.fract() == 0.0 && x.abs() < 1e15 {
        return format!("{}", x as i64);
    }
    format!("{x}")
}

#[inline]
fn ratio(value: f64, max: f64) -> f64 {
    let v = clean_zero_nan(value);
    let m = clean_zero_nan(max);
    let denom = if m > 1.0 { m } else { 1.0 };
    v / denom
}

// ============================================================================
// 1. PartyPulling Domain Kernels
// ============================================================================

pub const PULL_SEARCH_RADIUS: f64 = 2200.0;
pub const PULL_CONTACT_DISTANCE: f64 = 260.0;
pub const PULL_RETURN_DISTANCE: f64 = 180.0;
pub const PULL_AGGRO_TIMEOUT_MS: f64 = 8000.0;
pub const PULL_MOVE_TARGET_DRIFT: f64 = 200.0;
pub const PULL_ABANDON_DISTANCE: f64 = 5000.0;
pub const PULL_DELIVERY_MELEE_DISTANCE: f64 = 250.0;
pub const PULL_DELIVERY_CAMP_DISTANCE: f64 = 350.0;
pub const PULL_UNREACHABLE_RETRY_MS: f64 = 30000.0;
pub const PULL_ROUTE_SEARCH_BATCH: u32 = 5;
pub const PULL_ROUTE_SEARCH_COOLDOWN_MS: f64 = 5000.0;
pub const PULL_SOCIAL_RISK_RADIUS: f64 = 320.0;

#[inline]
pub fn pull_enabled(pull_mode: &str) -> bool {
    pull_mode == "bot" || pull_mode == "leader"
}

#[inline]
fn puller_rank(role: &str) -> Option<u8> {
    match role {
        "tank" => Some(0),
        "dagger" => Some(1),
        "dps" => Some(2),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PullCompanion<'a> {
    pub role: &'a str,
    pub actor_id: f64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PullerKind {
    None,
    Leader,
    Bot,
}

impl PullerKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Leader => "leader",
            Self::Bot => "bot",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullerResolution {
    pub kind: PullerKind,
    pub companion_index: Option<u32>,
}

pub fn resolve_puller(
    pull_mode: &str,
    has_leader_actor: bool,
    assigned_puller_id: f64,
    companions: &[PullCompanion<'_>],
) -> PullerResolution {
    if !pull_enabled(pull_mode) || !has_leader_actor {
        return PullerResolution {
            kind: PullerKind::None,
            companion_index: None,
        };
    }
    if pull_mode == "leader" {
        return PullerResolution {
            kind: PullerKind::Leader,
            companion_index: None,
        };
    }

    let mut eligible: Vec<(usize, u8, f64)> = companions
        .iter()
        .enumerate()
        .filter_map(|(idx, c)| puller_rank(c.role).map(|rank| (idx, rank, c.actor_id)))
        .collect();
    if eligible.is_empty() {
        return PullerResolution {
            kind: PullerKind::None,
            companion_index: None,
        };
    }

    eligible.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| f64_cmp_asc(a.2, b.2)));

    let assigned = if assigned_puller_id.is_finite() && assigned_puller_id != 0.0 {
        assigned_puller_id
    } else {
        0.0
    };
    let selected = if assigned != 0.0 {
        eligible.iter().find(|item| item.2 == assigned).copied()
    } else {
        Some(eligible[0])
    };

    match selected {
        Some((idx, _, _)) => PullerResolution {
            kind: PullerKind::Bot,
            companion_index: Some(idx as u32),
        },
        None => PullerResolution {
            kind: PullerKind::None,
            companion_index: None,
        },
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullPauseEval {
    pub reason: Option<&'static str>,
    pub clear_recovery: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn eval_pull_pause(
    has_regroup: bool,
    leader_dead: bool,
    has_recovery: bool,
    recovery_expires_at: f64,
    now: f64,
    combat_active: bool,
    puller_seated: bool,
    seated_count: u32,
    member_count: u32,
    has_pending_support: bool,
) -> PullPauseEval {
    if has_regroup {
        return PullPauseEval {
            reason: Some("party_regrouping"),
            clear_recovery: false,
        };
    }
    if leader_dead {
        return PullPauseEval {
            reason: Some("party_revival"),
            clear_recovery: false,
        };
    }
    let exp = clean_zero_nan(recovery_expires_at);
    if exp > now {
        return PullPauseEval {
            reason: Some("party_recharging"),
            clear_recovery: false,
        };
    }
    let clear_recovery = has_recovery;
    if combat_active {
        return PullPauseEval {
            reason: Some("party_under_attack"),
            clear_recovery,
        };
    }
    if puller_seated
        || (member_count > 0 && (seated_count as f64) / (member_count as f64) > 0.4)
    {
        return PullPauseEval {
            reason: Some("party_recovering"),
            clear_recovery,
        };
    }
    if has_pending_support {
        return PullPauseEval {
            reason: Some("party_buffing"),
            clear_recovery,
        };
    }
    PullPauseEval {
        reason: None,
        clear_recovery,
    }
}

#[inline]
pub fn pull_attack_range(role: &str, skill_range: f64) -> f64 {
    let baseline = if role == "archer" {
        700.0
    } else {
        PULL_DELIVERY_MELEE_DISTANCE
    };
    if skill_range.is_finite() {
        baseline.max(skill_range)
    } else {
        baseline
    }
}

#[allow(clippy::too_many_arguments)]
#[inline]
pub fn actor_can_engage(
    has_actor: bool,
    has_target: bool,
    protected_raid: bool,
    actor_x: f64,
    actor_y: f64,
    target_x: f64,
    target_y: f64,
    role: &str,
    skill_range: f64,
) -> bool {
    if !has_actor || !has_target || protected_raid {
        return false;
    }
    dist2d(actor_x, actor_y, target_x, target_y) <= pull_attack_range(role, skill_range)
}

#[inline]
pub fn target_delivered_to_camp(
    has_leader: bool,
    has_target: bool,
    leader_x: f64,
    leader_y: f64,
    target_x: f64,
    target_y: f64,
) -> bool {
    has_leader
        && has_target
        && dist2d(leader_x, leader_y, target_x, target_y) <= PULL_DELIVERY_CAMP_DISTANCE
}

#[allow(clippy::too_many_arguments)]
#[inline]
pub fn travelling_puller_away_from_camp(
    enabled: bool,
    puller_is_bot: bool,
    phase: &str,
    has_leader: bool,
    puller_x: f64,
    puller_y: f64,
    leader_x: f64,
    leader_y: f64,
) -> bool {
    enabled
        && puller_is_bot
        && matches!(phase, "approach" | "aggro" | "return")
        && has_leader
        && dist2d(puller_x, puller_y, leader_x, leader_y) > PULL_RETURN_DISTANCE
}

pub fn party_reference_level(levels: &[f64], leader_level: f64) -> f64 {
    let mut valid: Vec<f64> = levels.iter().copied().filter(|&l| l > 0.0).collect();
    valid.sort_by(|&a, &b| f64_cmp_asc(a, b));
    if valid.is_empty() {
        if leader_level.is_finite() && leader_level != 0.0 {
            leader_level
        } else {
            1.0
        }
    } else {
        valid[(valid.len() - 1) / 2]
    }
}

#[inline]
pub fn pull_social_radius(help_radius: f64, max_aggro_radius: f64) -> f64 {
    let help = if help_radius.is_finite() && help_radius > 0.0 {
        help_radius
    } else {
        0.0
    };
    let max_aggro = if max_aggro_radius.is_finite() {
        max_aggro_radius
    } else {
        f64::NAN
    };
    if max_aggro.is_nan() {
        f64::NAN
    } else {
        PULL_SOCIAL_RISK_RADIUS.max(help).max(max_aggro)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PullCrowdRecord {
    pub id: f64,
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PullScoreOut {
    pub score: f64,
    pub reasons: Vec<String>,
}

#[allow(clippy::too_many_arguments)]
pub fn score_pull_target(
    reference_level: f64,
    raw_target_level: f64,
    social_allies: f64,
    target_id: f64,
    target_x: f64,
    target_y: f64,
    leader_x: f64,
    leader_y: f64,
    bot_x: f64,
    bot_y: f64,
    crowd_records: &[PullCrowdRecord],
) -> PullScoreOut {
    let target_level = if !raw_target_level.is_nan() && raw_target_level != 0.0 {
        raw_target_level
    } else {
        reference_level
    };
    let level_gap = (target_level - reference_level).abs();
    let crowd = crowd_records
        .iter()
        .filter(|rec| {
            rec.id != target_id
                && dist2d(target_x, target_y, rec.x, rec.y) <= PULL_SOCIAL_RISK_RADIUS
        })
        .count() as f64;
    let camp_distance = dist2d(leader_x, leader_y, target_x, target_y);
    let approach_distance = dist2d(bot_x, bot_y, target_x, target_y);
    let score = js_round(
        1000.0
            - level_gap * 110.0
            - social_allies * 240.0
            - crowd * 60.0
            - camp_distance / 6.0
            - approach_distance / 12.0,
    );
    let reasons = vec![
        format!("level_gap:{}", js_num_str(level_gap)),
        format!("social:{}", js_num_str(social_allies)),
        format!("crowd:{}", js_num_str(crowd)),
        format!("camp:{}", js_num_str(js_round(camp_distance))),
    ];
    PullScoreOut { score, reasons }
}

#[derive(Clone, Copy, Debug)]
pub struct PullRankCandidate {
    pub score: f64,
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

pub fn rank_pull_candidates(
    bot_x: f64,
    bot_y: f64,
    bot_z: f64,
    candidates: &[PullRankCandidate],
) -> Vec<u32> {
    let mut indices: Vec<(u32, f64, f64)> = candidates
        .iter()
        .enumerate()
        .map(|(i, c)| {
            (
                i as u32,
                c.score,
                dist3d(bot_x, bot_y, bot_z, c.x, c.y, c.z),
            )
        })
        .collect();
    indices.sort_by(|a, b| {
        f64_cmp_desc(a.1, b.1).then_with(|| f64_cmp_asc(a.2, b.2))
    });
    indices.into_iter().map(|x| x.0).collect()
}

#[derive(Clone, Debug)]
pub struct PullBatchCandidateIn {
    pub raw_target_level: f64,
    pub social_allies: f64,
    pub target_id: f64,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
    pub crowd_records: Vec<PullCrowdRecord>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PullBatchRankedOut {
    pub index: u32,
    pub score: f64,
    pub reasons: Vec<String>,
}

pub fn score_and_rank_pull_targets(
    reference_level: f64,
    leader_x: f64,
    leader_y: f64,
    bot_x: f64,
    bot_y: f64,
    bot_z: f64,
    candidates: &[PullBatchCandidateIn],
) -> Vec<PullBatchRankedOut> {
    let mut items: Vec<(u32, f64, f64, Vec<String>)> = candidates
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let scored = score_pull_target(
                reference_level,
                c.raw_target_level,
                c.social_allies,
                c.target_id,
                c.loc_x,
                c.loc_y,
                leader_x,
                leader_y,
                bot_x,
                bot_y,
                &c.crowd_records,
            );
            (
                i as u32,
                scored.score,
                dist3d(bot_x, bot_y, bot_z, c.loc_x, c.loc_y, c.loc_z),
                scored.reasons,
            )
        })
        .collect();
    items.sort_by(|a, b| f64_cmp_desc(a.1, b.1).then_with(|| f64_cmp_asc(a.2, b.2)));
    items
        .into_iter()
        .map(|(index, score, _, reasons)| PullBatchRankedOut {
            index,
            score,
            reasons,
        })
        .collect()
}

pub fn rank_points_by_distance(
    bot_x: f64,
    bot_y: f64,
    bot_z: f64,
    points: &[Point3],
    max_distance: Option<f64>,
) -> Vec<u32> {
    let mut items: Vec<(u32, f64)> = points
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            let d = dist3d(bot_x, bot_y, bot_z, p.x, p.y, p.z);
            match max_distance {
                Some(limit) if !(d <= limit) => None,
                _ => Some((i as u32, d)),
            }
        })
        .collect();
    items.sort_by(|a, b| f64_cmp_asc(a.1, b.1));
    items.into_iter().map(|x| x.0).collect()
}

#[allow(clippy::too_many_arguments)]
#[inline]
pub fn should_abandon_pull_target(
    has_npc: bool,
    is_dead: bool,
    is_protected: bool,
    leader_x: f64,
    leader_y: f64,
    leader_z: f64,
    npc_x: f64,
    npc_y: f64,
    npc_z: f64,
) -> bool {
    !has_npc
        || is_dead
        || is_protected
        || dist3d(leader_x, leader_y, leader_z, npc_x, npc_y, npc_z) > PULL_ABANDON_DISTANCE
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PullKeepMoveOut {
    pub keep: bool,
    pub reset_stuck: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn eval_keep_pull_move(
    has_move_target: bool,
    move_phase: Option<&str>,
    phase: &str,
    moving: bool,
    has_stuck_ticks: bool,
    move_target_x: f64,
    move_target_y: f64,
    move_target_z: f64,
    target_x: f64,
    target_y: f64,
    target_z: f64,
) -> PullKeepMoveOut {
    if !has_move_target || move_phase != Some(phase) || !moving {
        return PullKeepMoveOut {
            keep: false,
            reset_stuck: false,
        };
    }
    let keep = if phase == "return" {
        true
    } else {
        dist3d(
            move_target_x,
            move_target_y,
            move_target_z,
            target_x,
            target_y,
            target_z,
        ) <= PULL_MOVE_TARGET_DRIFT
    };
    PullKeepMoveOut {
        keep,
        reset_stuck: has_stuck_ticks,
    }
}

#[allow(clippy::too_many_arguments)]
#[inline]
pub fn is_pull_route_unreachable(
    phase: &str,
    bot_x: f64,
    bot_y: f64,
    bot_z: f64,
    target_x: f64,
    target_y: f64,
    target_z: f64,
    diag_changed: bool,
    low_lod_warp: bool,
    route_usable_false: bool,
) -> bool {
    phase == "approach"
        && dist3d(bot_x, bot_y, bot_z, target_x, target_y, target_z) > PULL_CONTACT_DISTANCE
        && diag_changed
        && !low_lod_warp
        && route_usable_false
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullPhaseStepOut {
    pub outcome: &'static str,
    pub next_phase: String,
    pub clear_move: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn eval_pull_phase_step(
    phase: &str,
    bot_x: f64,
    bot_y: f64,
    bot_z: f64,
    target_x: f64,
    target_y: f64,
    target_z: f64,
    leader_x: f64,
    leader_y: f64,
    leader_z: f64,
    target_dest_matches_bot: bool,
    aggro_in_flight: bool,
    aggro_requested_at: f64,
    now: f64,
) -> PullPhaseStepOut {
    match phase {
        "approach" => {
            if dist3d(bot_x, bot_y, bot_z, target_x, target_y, target_z) > PULL_CONTACT_DISTANCE {
                PullPhaseStepOut {
                    outcome: "approach_move",
                    next_phase: "approach".to_string(),
                    clear_move: false,
                }
            } else {
                PullPhaseStepOut {
                    outcome: "approach_attack",
                    next_phase: "aggro".to_string(),
                    clear_move: true,
                }
            }
        }
        "aggro" => {
            let requested_at = clean_zero_nan(aggro_requested_at);
            let waiting_for_hit = (now - requested_at) < PULL_AGGRO_TIMEOUT_MS;
            if !target_dest_matches_bot && (aggro_in_flight || waiting_for_hit) {
                return PullPhaseStepOut {
                    outcome: "aggro_wait",
                    next_phase: "aggro".to_string(),
                    clear_move: false,
                };
            }
            if !target_dest_matches_bot {
                return PullPhaseStepOut {
                    outcome: "aggro_retry",
                    next_phase: "approach".to_string(),
                    clear_move: true,
                };
            }
            if dist3d(bot_x, bot_y, bot_z, leader_x, leader_y, leader_z) > PULL_RETURN_DISTANCE {
                PullPhaseStepOut {
                    outcome: "aggro_confirmed_return_move",
                    next_phase: "return".to_string(),
                    clear_move: false,
                }
            } else {
                PullPhaseStepOut {
                    outcome: "aggro_confirmed_deliver",
                    next_phase: "engage".to_string(),
                    clear_move: true,
                }
            }
        }
        "return" => {
            if dist3d(bot_x, bot_y, bot_z, leader_x, leader_y, leader_z) > PULL_RETURN_DISTANCE {
                PullPhaseStepOut {
                    outcome: "return_move",
                    next_phase: "return".to_string(),
                    clear_move: false,
                }
            } else {
                PullPhaseStepOut {
                    outcome: "return_deliver",
                    next_phase: "engage".to_string(),
                    clear_move: true,
                }
            }
        }
        "engage" => PullPhaseStepOut {
            outcome: "engage",
            next_phase: "engage".to_string(),
            clear_move: false,
        },
        other => PullPhaseStepOut {
            outcome: "wait_for_mob",
            next_phase: other.to_string(),
            clear_move: false,
        },
    }
}

#[allow(clippy::too_many_arguments)]
#[inline]
pub fn eval_pull_current_engageable(
    has_puller_actor: bool,
    has_leader_actor: bool,
    puller_x: f64,
    puller_y: f64,
    leader_x: f64,
    leader_y: f64,
    has_target: bool,
    target_x: f64,
    target_y: f64,
    source: &str,
    phase: &str,
    companion_engageable: bool,
) -> bool {
    if source == "bot" {
        let puller_back = has_puller_actor
            && has_leader_actor
            && dist2d(puller_x, puller_y, leader_x, leader_y) <= PULL_RETURN_DISTANCE;
        let delivered = target_delivered_to_camp(
            has_leader_actor,
            has_target,
            leader_x,
            leader_y,
            target_x,
            target_y,
        );
        phase == "engage" || (phase == "return" && puller_back && delivered)
    } else {
        companion_engageable
    }
}

// ============================================================================
// 2. PartyRaidCombat Domain Kernels
// ============================================================================

pub const RAID_ACTION_RETRY_MS: f64 = 8000.0;
pub const RAID_AGGRESSION_RETRY_MS: f64 = 5000.0;
pub const RAID_RECOVERY_BUFF_WAIT_MS: f64 = 8000.0;
pub const RAID_RECHARGE_APPROACH_RETRY_MS: f64 = 3000.0;
pub const RAID_HEALER_HOLD_RANGE: f64 = 700.0;
pub const RAID_HEALER_BUFF_MIN_MP: f64 = 0.5;
pub const RAID_RECHARGE_MP_RESERVE: f64 = 0.35;

#[derive(Clone, Debug)]
pub struct RaidTankCandidate<'a> {
    pub actor_id: f64,
    pub role: &'a str,
    pub is_helper: bool,
}

pub fn main_raid_tank_index(
    party_leader_id: f64,
    candidates: &[RaidTankCandidate<'_>],
) -> Option<u32> {
    let leader_id = clean_zero_nan(party_leader_id);
    if let Some((idx, _)) = candidates.iter().enumerate().find(|(_, c)| {
        !c.is_helper && clean_zero_nan(c.actor_id) == leader_id && c.role == "tank"
    }) {
        return Some(idx as u32);
    }
    candidates
        .iter()
        .enumerate()
        .find(|(_, c)| !c.is_helper && c.role == "tank")
        .map(|(idx, _)| idx as u32)
}

pub fn raid_action_key(target_id: f64, effect: &str, skill_id: f64) -> String {
    let tid = clean_zero_nan(target_id);
    let eff = effect.to_ascii_lowercase();
    if !eff.is_empty() {
        format!("{}:{eff}", js_num_str(tid))
    } else {
        let sid = clean_zero_nan(skill_id);
        format!("{}:{}", js_num_str(tid), js_num_str(sid))
    }
}

#[derive(Clone, Debug)]
pub struct RaidPickupMember<'a> {
    pub actor_id: f64,
    pub role: &'a str,
    pub is_music_fighter: bool,
    pub is_main_tank: bool,
    pub is_player_leader: bool,
    pub is_helper: bool,
    pub casts: bool,
    pub can_use_basic_action: bool,
    pub can_move: bool,
    pub has_aggression: bool,
    pub aggression_usable: bool,
    pub aggression_distance: f64,
    pub aggression_effect: &'a str,
    pub aggression_skill_id: f64,
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct RaidPickupTarget {
    pub id: f64,
    pub is_boss: bool,
    pub alive: bool,
    pub dest_id: f64,
    pub disabled: bool,
    pub rooted: bool,
    pub is_focus_minion: bool,
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

#[derive(Clone, Debug)]
pub struct RaidClaimEntry<'a> {
    pub key: &'a str,
    pub until: f64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RaidPickupResult {
    pub member_index: Option<u32>,
    pub target_index: Option<u32>,
    pub prune_claims: bool,
}

pub fn raid_minion_pickup(
    now: f64,
    members: &[RaidPickupMember<'_>],
    targets: &[RaidPickupTarget],
    claims: &[RaidClaimEntry<'_>],
) -> RaidPickupResult {
    let mut holder_ids: HashSet<u64> = HashSet::new();
    let mut member_by_id: HashMap<u64, usize> = HashMap::new();
    let mut provider_indices: Vec<usize> = Vec::new();

    for (idx, m) in members.iter().enumerate() {
        let id_val = m.actor_id;
        let is_holder = m.is_main_tank || (!m.is_helper && m.has_aggression);
        if is_holder && !id_val.is_nan() {
            let key = if id_val == 0.0 {
                0.0_f64.to_bits()
            } else {
                id_val.to_bits()
            };
            holder_ids.insert(key);
        }
        if !id_val.is_nan() {
            let key = if id_val == 0.0 {
                0.0_f64.to_bits()
            } else {
                id_val.to_bits()
            };
            member_by_id.entry(key).or_insert(idx);
        }
        if is_holder
            && !m.is_main_tank
            && !m.is_player_leader
            && !m.casts
            && m.can_use_basic_action
            && m.aggression_usable
        {
            provider_indices.push(idx);
        }
    }

    let mut candidate_targets: Vec<(usize, u8, bool, f64)> = Vec::new();
    for (idx, t) in targets.iter().enumerate() {
        if t.is_boss || !t.alive || t.disabled || t.rooted {
            continue;
        }
        let victim_id = clean_zero_nan(t.dest_id);
        let victim_bits = if victim_id == 0.0 {
            0.0_f64.to_bits()
        } else {
            victim_id.to_bits()
        };
        if holder_ids.contains(&victim_bits) {
            continue;
        }
        let Some(&victim_idx) = member_by_id.get(&victim_bits) else {
            continue;
        };
        let victim = &members[victim_idx];
        let prio = if (victim.role == "healer" || victim.role == "buffer")
            && !victim.is_music_fighter
        {
            0
        } else if victim.role == "archer" || victim.role == "mage" {
            1
        } else {
            2
        };
        candidate_targets.push((idx, prio, t.is_focus_minion, t.id));
    }

    candidate_targets.sort_by(|a, b| {
        a.1.cmp(&b.1)
            .then_with(|| b.2.cmp(&a.2))
            .then_with(|| f64_cmp_asc(a.3, b.3))
    });

    let mut claim_map: HashMap<&str, f64> = HashMap::with_capacity(claims.len());
    for c in claims {
        claim_map.insert(c.key, clean_zero_nan(c.until));
    }

    let mut prune_claims = false;
    for (t_idx, _, _, _) in candidate_targets {
        let t = &targets[t_idx];
        let mut matched: Vec<(usize, f64, f64)> = Vec::new();
        for &m_idx in &provider_indices {
            let m = &members[m_idx];
            let distance = dist3d(m.x, m.y, m.z, t.x, t.y, t.z);
            let skill_dist = clean_zero_nan(m.aggression_distance);
            if !(distance <= 1800.0 && (m.can_move || distance <= skill_dist)) {
                continue;
            }
            prune_claims = true;
            let key = raid_action_key(t.id, m.aggression_effect, m.aggression_skill_id);
            let until = claim_map.get(key.as_str()).copied().unwrap_or(0.0);
            if until <= now {
                matched.push((m_idx, distance, m.actor_id));
            }
        }
        if !matched.is_empty() {
            matched.sort_by(|a, b| {
                f64_cmp_asc(a.1, b.1).then_with(|| f64_cmp_asc(a.2, b.2))
            });
            return RaidPickupResult {
                member_index: Some(matched[0].0 as u32),
                target_index: Some(t_idx as u32),
                prune_claims,
            };
        }
    }

    RaidPickupResult {
        member_index: None,
        target_index: None,
        prune_claims,
    }
}

#[inline]
pub fn anchor_covered_for_support(
    has_anchor: bool,
    anchor_alive: bool,
    anchor_hp: f64,
    anchor_max_hp: f64,
    anchor_heal_below: f64,
    rescue_at: f64,
    has_incoming_heal: bool,
) -> bool {
    if !has_anchor {
        return true;
    }
    if !anchor_alive {
        return false;
    }
    let hp_ratio = ratio(anchor_hp, anchor_max_hp);
    if hp_ratio >= anchor_heal_below {
        return true;
    }
    hp_ratio > rescue_at && has_incoming_heal
}

#[inline]
pub fn is_regular_raid_buffer(role: &str, is_music_fighter: bool) -> bool {
    role == "healer" || (role == "buffer" && !is_music_fighter)
}

#[inline]
pub fn in_ally_cast_range(
    radius: f64,
    has_locs: bool,
    px: f64,
    py: f64,
    tx: f64,
    ty: f64,
) -> bool {
    let r = if radius.is_finite() && radius > 0.0 {
        radius
    } else {
        0.0
    };
    if r <= 0.0 || !has_locs {
        true
    } else {
        dist2d(px, py, tx, ty) <= r
    }
}

#[derive(Clone, Debug)]
pub struct RaidBuffMember<'a> {
    pub role: &'a str,
    pub is_music_fighter: bool,
    pub is_player_leader: bool,
    pub mp: f64,
    pub max_mp: f64,
    pub casts: bool,
    pub has_pending_support: bool,
    pub pending_has_expires_at: bool,
    pub pending_expires_at: f64,
    pub can_cast: bool,
    pub under_attack_by_id: bool,
    pub anchor_has_incoming_heal: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RaidBuffPlanOut {
    pub recovery_support_indices: Vec<u32>,
    pub clear_pending_indices: Vec<u32>,
    pub ready_provider_indices: Vec<u32>,
    pub regular_ready_indices: Vec<u32>,
    pub music_ready_indices: Vec<u32>,
}

#[allow(clippy::too_many_arguments)]
pub fn eval_raid_buff_plan(
    now: f64,
    has_regular_providers: bool,
    has_anchor: bool,
    anchor_role: &str,
    anchor_alive: bool,
    anchor_hp: f64,
    anchor_max_hp: f64,
    anchor_heal_below_override: Option<f64>,
    raid_tank_heal_below: f64,
    default_heal_below: f64,
    rescue_at: f64,
    session_index: Option<u32>,
    under_attack: bool,
    has_under_attack_ids: bool,
    members: &[RaidBuffMember<'_>],
) -> RaidBuffPlanOut {
    let heal_below = anchor_heal_below_override.unwrap_or_else(|| {
        if has_anchor && anchor_role == "tank" {
            raid_tank_heal_below
        } else {
            default_heal_below
        }
    });

    let mut recovery_support_indices = Vec::new();
    let mut clear_pending_indices = Vec::new();
    let mut ready_provider_indices = Vec::new();
    let mut regular_ready_indices = Vec::new();
    let mut music_ready_indices = Vec::new();

    for (idx, m) in members.iter().enumerate() {
        let idx_u32 = idx as u32;
        let mp_ratio = ratio(m.mp, m.max_mp);
        let in_recovery_support = if has_regular_providers {
            true
        } else if m.is_player_leader || m.role == "tank" {
            false
        } else if m.role == "healer" {
            mp_ratio >= RAID_HEALER_BUFF_MIN_MP
        } else {
            true
        };
        if in_recovery_support {
            recovery_support_indices.push(idx_u32);
        }

        let is_member_under_attack = if has_under_attack_ids {
            m.under_attack_by_id
        } else {
            session_index == Some(idx_u32) && under_attack
        };
        let eligible_healer = mp_ratio >= RAID_HEALER_BUFF_MIN_MP
            && !is_member_under_attack
            && anchor_covered_for_support(
                has_anchor,
                anchor_alive,
                anchor_hp,
                anchor_max_hp,
                heal_below,
                rescue_at,
                m.anchor_has_incoming_heal,
            );
        let in_support = if has_regular_providers {
            true
        } else {
            in_recovery_support && (m.role != "healer" || eligible_healer)
        };

        if in_support {
            let pending_expired = m.has_pending_support
                && m.pending_has_expires_at
                && clean_zero_nan(m.pending_expires_at) <= now;
            if pending_expired && !m.casts {
                clear_pending_indices.push(idx_u32);
            }
            let pending_active = m.has_pending_support && !pending_expired;
            let is_ready = !m.casts && !pending_active && m.can_cast;
            if is_ready {
                ready_provider_indices.push(idx_u32);
                if is_regular_raid_buffer(m.role, m.is_music_fighter) {
                    regular_ready_indices.push(idx_u32);
                }
                if m.role != "healer" {
                    music_ready_indices.push(idx_u32);
                }
            }
        }
    }

    RaidBuffPlanOut {
        recovery_support_indices,
        clear_pending_indices,
        ready_provider_indices,
        regular_ready_indices,
        music_ready_indices,
    }
}

#[inline]
pub fn raid_healing_range(heal_skill_distance: f64) -> f64 {
    let d = if heal_skill_distance.is_finite() && heal_skill_distance != 0.0 {
        heal_skill_distance
    } else {
        RAID_HEALER_HOLD_RANGE
    };
    RAID_HEALER_HOLD_RANGE.min(d)
}

#[derive(Clone, Debug)]
pub struct RechargeCandidate<'a> {
    pub actor_id: f64,
    pub role: &'a str,
    pub is_ranged: bool,
    pub mp: f64,
    pub max_mp: f64,
    pub excluded: bool,
}

pub fn rank_recharge_candidates(
    combat: bool,
    candidates: &[RechargeCandidate<'_>],
) -> Vec<u32> {
    let mut ranked: Vec<(u32, bool, f64, f64)> = candidates
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            if c.excluded {
                return None;
            }
            let mp_ratio = ratio(c.mp, c.max_mp);
            let keep = if c.role == "healer" {
                mp_ratio < 0.2
            } else {
                combat && c.is_ranged && mp_ratio < 0.5
            };
            if keep {
                Some((i as u32, c.role == "healer", mp_ratio, c.actor_id))
            } else {
                None
            }
        })
        .collect();
    ranked.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| f64_cmp_asc(a.2, b.2))
            .then_with(|| f64_cmp_asc(a.3, b.3))
    });
    ranked.into_iter().map(|x| x.0).collect()
}

#[inline]
fn cast_position(from: Point3, target: Point3, range: f64) -> Point3 {
    let length = hypot3(target.x - from.x, target.y - from.y, target.z - from.z);
    let fraction = if length > 0.0 {
        (length - range).max(0.0) / length
    } else {
        0.0
    };
    Point3 {
        x: js_round(from.x + (target.x - from.x) * fraction),
        y: js_round(from.y + (target.y - from.y) * fraction),
        z: js_round(from.z + (target.z - from.z) * fraction),
    }
}

pub fn recharge_approach_goals(
    from: Point3,
    anchor: Point3,
    target: Point3,
    skill_distance: f64,
    heal_range: f64,
    cast_range_margin: f64,
) -> Vec<Point3> {
    let range = (clean_zero_nan(skill_distance) - cast_range_margin).max(0.0);
    let candidates = [
        cast_position(from, target, range),
        cast_position(anchor, target, range),
        target,
    ];
    candidates
        .into_iter()
        .filter(|g| {
            dist3d(g.x, g.y, g.z, anchor.x, anchor.y, anchor.z) <= heal_range
                && dist3d(g.x, g.y, g.z, from.x, from.y, from.z) > 0.0
        })
        .collect()
}

pub fn recharge_route_guard(
    anchor_ready: bool,
    center: Point3,
    bot_loc: Point3,
    heal_range: f64,
    complete: bool,
    route: &[Point3],
) -> bool {
    if !anchor_ready {
        return false;
    }
    let bot_dist = dist3d(bot_loc.x, bot_loc.y, bot_loc.z, center.x, center.y, center.z);
    let limit = if bot_dist.is_nan() {
        f64::NAN
    } else {
        heal_range.max(bot_dist)
    };
    let end_ok = !complete
        || (!route.is_empty()
            && route.last().is_some_and(|last| {
                dist3d(last.x, last.y, last.z, center.x, center.y, center.z) <= heal_range
            }));
    end_ok
        && route
            .iter()
            .all(|wp| dist3d(wp.x, wp.y, wp.z, center.x, center.y, center.z) <= limit)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RaidTickPhaseOut {
    pub boss_held_by_tank: bool,
    pub wait_for_tank: bool,
    pub combat_target_is_boss: bool,
    pub should_taunt_boss: bool,
    pub decision_action: &'static str,
}

#[allow(clippy::too_many_arguments)]
pub fn eval_raid_tick_phase(
    is_raid_tank: bool,
    raid_tank_alive: bool,
    boss_dest_id: f64,
    raid_tank_id: f64,
    bot_id: f64,
    raid_opened_boss_id: f64,
    boss_id: f64,
    has_focus_minion: bool,
    has_aggression: bool,
    aggression_usable: bool,
    can_attempt_boss_taunt: bool,
) -> RaidTickPhaseOut {
    let b_dest = clean_zero_nan(boss_dest_id);
    let boss_held_by_tank =
        raid_tank_alive && !raid_tank_id.is_nan() && b_dest == clean_zero_nan(raid_tank_id);
    let wait_for_tank = !is_raid_tank
        && !boss_held_by_tank
        && (raid_opened_boss_id != boss_id || b_dest == bot_id);
    let combat_target_is_boss = is_raid_tank || !has_focus_minion;
    let should_taunt_boss = is_raid_tank
        && b_dest != bot_id
        && has_aggression
        && aggression_usable
        && can_attempt_boss_taunt;
    let decision_action = if is_raid_tank {
        "raid_hold_boss"
    } else if combat_target_is_boss {
        "raid_damage_boss"
    } else {
        "raid_focus_add"
    };
    RaidTickPhaseOut {
        boss_held_by_tank,
        wait_for_tank,
        combat_target_is_boss,
        should_taunt_boss,
        decision_action,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RaidHealerTickOut {
    pub wounded_anchor: bool,
    pub mode: &'static str,
    pub should_sit: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn eval_raid_healer_tick(
    has_support_anchor: bool,
    anchor_in_support_members: bool,
    anchor_is_raid_tank: bool,
    anchor_hp: f64,
    anchor_max_hp: f64,
    raid_tank_heal_below: f64,
    default_heal_below: f64,
    heal_range: f64,
    dist_to_anchor: f64,
    needs_heal_route: bool,
    can_move: bool,
    towards: bool,
    has_attackers: bool,
    under_direct_attack: bool,
    all_near_within_900: bool,
    bot_mp: f64,
    bot_max_mp: f64,
    seated: bool,
) -> RaidHealerTickOut {
    let anchor_heal_below = if anchor_is_raid_tank {
        raid_tank_heal_below
    } else {
        default_heal_below
    };
    let wounded_anchor = has_support_anchor
        && anchor_in_support_members
        && ratio(anchor_hp, anchor_max_hp) < anchor_heal_below;
    let hold_range = if wounded_anchor {
        heal_range
    } else {
        RAID_HEALER_HOLD_RANGE
    };
    if has_support_anchor && (dist_to_anchor > hold_range || needs_heal_route) && can_move {
        return RaidHealerTickOut {
            wounded_anchor,
            mode: "approach",
            should_sit: false,
        };
    }
    let mp_threshold = if seated { 0.98 } else { 0.9 };
    if !wounded_anchor
        && !has_attackers
        && !under_direct_attack
        && !towards
        && all_near_within_900
        && ratio(bot_mp, bot_max_mp) < mp_threshold
    {
        return RaidHealerTickOut {
            wounded_anchor,
            mode: "recovery",
            should_sit: !seated,
        };
    }
    RaidHealerTickOut {
        wounded_anchor,
        mode: "ready",
        should_sit: false,
    }
}

// ============================================================================
// 3. PartyAwareness Domain Kernels
// ============================================================================

pub const RECENT_INCOMING_THREAT_MS: f64 = 5000.0;
pub const THREAT_PROJECTION_MAX_AGE_MS: f64 = 150.0;
pub const NPC_THREAT_RADIUS: f64 = 1500.0;
pub const PARTY_DEFENSE_RADIUS: f64 = 2500.0;
pub const MAX_VERTICAL_GAP: f64 = 1200.0;

#[inline]
pub fn within_combat_height(actor_z: f64, target_z: f64) -> bool {
    (clean_zero_nan(actor_z) - clean_zero_nan(target_z)).abs() <= MAX_VERTICAL_GAP
}

#[allow(clippy::too_many_arguments)]
#[inline]
pub fn within_party_defense_range(
    has_center: bool,
    has_actor: bool,
    same_actor: bool,
    has_observer: bool,
    center_x: f64,
    center_y: f64,
    center_z: f64,
    actor_x: f64,
    actor_y: f64,
    actor_z: f64,
) -> bool {
    if !has_center || !has_actor {
        return false;
    }
    if same_actor {
        return true;
    }
    dist2d_or_zero(actor_x, actor_y, center_x, center_y) <= PARTY_DEFENSE_RADIUS
        && (!has_observer || within_combat_height(center_z, actor_z))
}

pub fn player_scan_reach(center_x: f64, center_y: f64, members: &[Point2]) -> f64 {
    let mut reach = 0.0_f64;
    for m in members {
        let away = dist2d_or_zero(m.x, m.y, center_x, center_y);
        if away.is_finite() && away > reach {
            reach = away;
        }
    }
    reach
}

pub fn player_in_member_radius(
    actor_x: f64,
    actor_y: f64,
    radius: f64,
    members: &[Point2],
) -> bool {
    members
        .iter()
        .any(|m| dist2d_or_zero(actor_x, actor_y, m.x, m.y) <= radius)
}

#[allow(clippy::too_many_arguments)]
#[inline]
pub fn recent_incoming_valid(
    has_threat_id: bool,
    has_actor: bool,
    now: f64,
    threat_at: f64,
    npc_exists: bool,
    npc_attackable: bool,
    npc_dead: bool,
    actor_x: f64,
    actor_y: f64,
    actor_z: f64,
    npc_x: f64,
    npc_y: f64,
    npc_z: f64,
    npc_radius: f64,
) -> bool {
    if !has_threat_id || (now - clean_zero_nan(threat_at)) > RECENT_INCOMING_THREAT_MS || !has_actor {
        return false;
    }
    if !npc_exists || !npc_attackable || npc_dead {
        return false;
    }
    if !within_combat_height(actor_z, npc_z) {
        return false;
    }
    dist2d_or_zero(npc_x, npc_y, actor_x, actor_y) <= npc_radius
}

#[derive(Clone, Copy, Debug)]
pub struct AwareNpcAttack {
    pub attackable: bool,
    pub dead: bool,
    pub state_dead: bool,
    pub dest_id: f64,
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

#[inline]
fn live_attackable_and_direct(
    npc: &AwareNpcAttack,
    actor_id: f64,
    actor_z: f64,
) -> bool {
    npc.attackable
        && !npc.dead
        && !npc.state_dead
        && clean_zero_nan(npc.dest_id) == actor_id
        && within_combat_height(actor_z, npc.z)
}

pub fn filter_attacking_npcs(
    actor_id: f64,
    actor_x: f64,
    actor_y: f64,
    actor_z: f64,
    radius: f64,
    check_radius: bool,
    npcs: &[AwareNpcAttack],
) -> Vec<u32> {
    let aid = clean_zero_nan(actor_id);
    if aid == 0.0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (idx, npc) in npcs.iter().enumerate() {
        if check_radius && !(dist2d(npc.x, npc.y, actor_x, actor_y) <= radius) {
            continue;
        }
        if live_attackable_and_direct(npc, aid, actor_z) {
            out.push(idx as u32);
        }
    }
    out
}

pub fn has_direct_attacker(
    actor_id: f64,
    actor_z: f64,
    npcs: &[AwareNpcAttack],
) -> bool {
    let aid = clean_zero_nan(actor_id);
    npcs.iter()
        .any(|npc| live_attackable_and_direct(npc, aid, actor_z))
}

#[derive(Clone, Copy, Debug)]
pub struct AwareNpcThreatCheck {
    pub attackable: bool,
    pub dead: bool,
    pub state_dead: bool,
    pub dest_id: f64,
    pub hating: f64,
    pub z: f64,
}

pub fn find_threatening_npc(
    actor_id: f64,
    actor_z: f64,
    npcs: &[AwareNpcThreatCheck],
) -> Option<u32> {
    let aid = clean_zero_nan(actor_id);
    if aid == 0.0 {
        return None;
    }
    for (idx, npc) in npcs.iter().enumerate() {
        if npc.attackable
            && !npc.dead
            && !npc.state_dead
            && within_combat_height(actor_z, npc.z)
            && (clean_zero_nan(npc.dest_id) == aid || clean_zero_nan(npc.hating) > 0.0)
        {
            return Some(idx as u32);
        }
    }
    None
}

#[derive(Clone, Debug)]
pub struct AwareMember<'a> {
    pub actor_id: f64,
    pub role: &'a str,
    pub is_leader: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct AwarePartyNpc {
    pub id: f64,
    pub dest_id: f64,
    pub protected_raid: bool,
    pub engaged_raid: bool,
    pub is_raid_boss: bool,
    pub disabled: bool,
    pub attackable: bool,
    pub dead: bool,
}

pub fn pick_raid_threat(npcs: &[AwarePartyNpc]) -> Option<u32> {
    let mut matches: Vec<(u32, f64)> = npcs
        .iter()
        .enumerate()
        .filter_map(|(idx, npc)| {
            if npc.protected_raid && !npc.engaged_raid && npc.attackable && !npc.dead {
                Some((idx as u32, npc.id))
            } else {
                None
            }
        })
        .collect();
    matches.sort_by(|a, b| f64_cmp_asc(a.1, b.1));
    matches.first().map(|x| x.0)
}

pub fn pick_npc_threat(
    puller_id: f64,
    members: &[AwareMember<'_>],
    npcs: &[AwarePartyNpc],
) -> Option<u32> {
    let clean_puller_id = clean_zero_nan(puller_id);
    let mut matches: Vec<(u32, f64, f64)> = Vec::new();
    for (idx, npc) in npcs.iter().enumerate() {
        let controlled_minion = npc.engaged_raid && !npc.is_raid_boss && npc.disabled;
        if (!npc.protected_raid || npc.engaged_raid)
            && !controlled_minion
            && npc.attackable
            && !npc.dead
        {
            let target_id = clean_zero_nan(npc.dest_id);
            let target_member = members
                .iter()
                .find(|m| !m.actor_id.is_nan() && m.actor_id == target_id);
            let threat_prio = match target_member {
                None => i32::MAX as f64,
                Some(m) => {
                    if target_id == clean_puller_id {
                        0.0
                    } else if m.role == "healer" {
                        1.0
                    } else if m.role == "buffer" {
                        2.0
                    } else if m.is_leader {
                        3.0
                    } else {
                        4.0
                    }
                }
            };
            let raid_prio = if npc.engaged_raid {
                if npc.is_raid_boss {
                    0.0
                } else if npc.disabled {
                    200.0
                } else {
                    100.0
                }
            } else {
                50.0
            };
            matches.push((idx as u32, raid_prio + threat_prio, npc.id));
        }
    }
    matches.sort_by(|a, b| {
        f64_cmp_asc(a.1, b.1).then_with(|| f64_cmp_asc(a.2, b.2))
    });
    matches.first().map(|x| x.0)
}

#[inline]
pub fn awareness_options_key(npc_radius: f64, player_radius: f64) -> String {
    let nr = if !npc_radius.is_nan() && npc_radius != 0.0 {
        npc_radius
    } else {
        NPC_THREAT_RADIUS
    };
    let pr = if !player_radius.is_nan() && player_radius != 0.0 {
        player_radius
    } else {
        1800.0
    };
    format!("{}:{}", js_num_str(nr), js_num_str(pr))
}

#[inline]
pub fn awareness_max_age_ms(opt_max_age: Option<f64>) -> f64 {
    let raw = opt_max_age.unwrap_or(THREAT_PROJECTION_MAX_AGE_MS);
    if !raw.is_nan() && raw > 0.0 {
        raw
    } else {
        0.0
    }
}

#[allow(clippy::too_many_arguments)]
#[inline]
pub fn cached_threat_usable(
    has_entry: bool,
    now: f64,
    created_at: f64,
    max_age_ms: f64,
    options_key_matches: bool,
    same_npc_registry: bool,
    same_npc_radius_reader: bool,
    entry_npc_threat_rev: f64,
    world_npc_threat_rev: f64,
    entry_user_rev: f64,
    world_user_rev: f64,
    has_actor: bool,
    actor_dead: bool,
    actor_state_dead: bool,
    is_recent_incoming_source: bool,
    projected_target_id: f64,
    current_target_id: f64,
) -> bool {
    if !has_entry || (now - created_at) > max_age_ms {
        return false;
    }
    if !options_key_matches || !same_npc_registry || !same_npc_radius_reader {
        return false;
    }
    if clean_zero_nan(entry_npc_threat_rev) != clean_zero_nan(world_npc_threat_rev) {
        return false;
    }
    if clean_zero_nan(entry_user_rev) != clean_zero_nan(world_user_rev) {
        return false;
    }
    if !has_actor {
        return true;
    }
    if actor_dead || actor_state_dead {
        return false;
    }
    if !is_recent_incoming_source
        && clean_zero_nan(projected_target_id) != clean_zero_nan(current_target_id)
    {
        return false;
    }
    true
}

#[inline]
pub fn leader_npc_target_valid(
    protected_raid: bool,
    engaged_raid: bool,
    allow_player_raid: bool,
    attackable: bool,
    dead: bool,
    leader_z: f64,
    npc_z: f64,
) -> bool {
    let allowed_raid = allow_player_raid && engaged_raid;
    (!protected_raid || allowed_raid) && attackable && !dead && within_combat_height(leader_z, npc_z)
}

#[inline]
pub fn leader_player_target_valid(
    online: bool,
    is_ally: bool,
    karma: f64,
    pvp_flag: f64,
) -> bool {
    online && !is_ally && (karma > 0.0 || pvp_flag > 0.0)
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pull_resolve_puller_ranks_and_explicit_order() {
        let companions = vec![
            PullCompanion { role: "healer", actor_id: 10.0 },
            PullCompanion { role: "dps", actor_id: 11.0 },
            PullCompanion { role: "dagger", actor_id: 12.0 },
            PullCompanion { role: "tank", actor_id: 13.0 },
        ];
        assert_eq!(
            resolve_puller("off", true, 0.0, &companions),
            PullerResolution { kind: PullerKind::None, companion_index: None }
        );
        assert_eq!(
            resolve_puller("leader", true, 0.0, &companions),
            PullerResolution { kind: PullerKind::Leader, companion_index: None }
        );
        assert_eq!(
            resolve_puller("bot", true, 0.0, &companions),
            PullerResolution { kind: PullerKind::Bot, companion_index: Some(3) }
        );
        // Explicit pullerId missing -> fail closed (null in JS)
        assert_eq!(
            resolve_puller("bot", true, 999.0, &companions),
            PullerResolution { kind: PullerKind::None, companion_index: None }
        );
        // Explicit pullerId present
        assert_eq!(
            resolve_puller("bot", true, 12.0, &companions),
            PullerResolution { kind: PullerKind::Bot, companion_index: Some(2) }
        );
    }

    #[test]
    fn pull_pause_eval_precedence_and_recovery_cleanup() {
        let p1 = eval_pull_pause(true, true, true, 5000.0, 1000.0, true, true, 3, 3, true);
        assert_eq!(p1.reason, Some("party_regrouping"));
        assert!(!p1.clear_recovery);

        let p2 = eval_pull_pause(false, false, true, 5000.0, 1000.0, true, true, 3, 3, true);
        assert_eq!(p2.reason, Some("party_recharging"));

        // Expired recovery clears flag and checks combat next
        let p3 = eval_pull_pause(false, false, true, 900.0, 1000.0, false, false, 2, 4, false);
        assert_eq!(p3.reason, Some("party_recovering")); // 2/4 = 0.5 > 0.4
        assert!(p3.clear_recovery);

        let p4 = eval_pull_pause(false, false, false, 900.0, 1000.0, false, false, 1, 3, false);
        assert_eq!(p4.reason, None); // 1/3 = 0.33 <= 0.4

        let p5 = eval_pull_pause(false, false, false, 900.0, 1000.0, false, false, 2, 5, false);
        assert_eq!(p5.reason, None); // 2/5 = 0.4 not > 0.4
    }

    #[test]
    fn pull_score_and_rank_nan_safe() {
        let ref_lvl = party_reference_level(&[40.0, 44.0, 42.0, 0.0], 10.0);
        assert_eq!(ref_lvl, 42.0);
        assert_eq!(party_reference_level(&[0.0, -1.0], 35.0), 35.0);
        assert_eq!(party_reference_level(&[], 0.0), 1.0);

        let crowd = vec![
            PullCrowdRecord { id: 100.0, x: 1000.0, y: 1000.0 },
            PullCrowdRecord { id: 101.0, x: 1100.0, y: 1000.0 },
            PullCrowdRecord { id: 102.0, x: 1500.0, y: 1000.0 },
        ];
        let scored = score_pull_target(
            42.0, 44.0, 1.0, 100.0, 1000.0, 1000.0, 700.0, 1000.0, 400.0, 1000.0, &crowd,
        );
        // levelGap=2 -> -220, social=1 -> -240, crowd=1 (101 within 320) -> -60
        // campDist=300 -> -50, approachDist=600 -> -50 => 1000 - 220 - 240 - 60 - 50 - 50 = 380
        assert_eq!(scored.score, 380.0);
        assert_eq!(scored.reasons, vec!["level_gap:2", "social:1", "crowd:1", "camp:300"]);

        let ranked = rank_pull_candidates(
            0.0, 0.0, 0.0,
            &[
                PullRankCandidate { score: 100.0, x: 200.0, y: 0.0, z: 0.0 },
                PullRankCandidate { score: f64::NAN, x: 10.0, y: 0.0, z: 0.0 },
                PullRankCandidate { score: 100.0, x: 50.0, y: 0.0, z: 0.0 },
                PullRankCandidate { score: 200.0, x: 300.0, y: 0.0, z: 0.0 },
            ],
        );
        assert_eq!(ranked, vec![3, 2, 0, 1]);
    }

    #[test]
    fn pull_phase_step_transitions() {
        let s1 = eval_pull_phase_step(
            "approach", 0.0, 0.0, 0.0, 300.0, 0.0, 0.0, 0.0, 0.0, 0.0, false, false, 0.0, 1000.0,
        );
        assert_eq!(s1.outcome, "approach_move");
        assert_eq!(s1.next_phase, "approach");

        let s2 = eval_pull_phase_step(
            "approach", 0.0, 0.0, 0.0, 200.0, 0.0, 0.0, 0.0, 0.0, 0.0, false, false, 0.0, 1000.0,
        );
        assert_eq!(s2.outcome, "approach_attack");
        assert_eq!(s2.next_phase, "aggro");
        assert!(s2.clear_move);

        let s3 = eval_pull_phase_step(
            "aggro", 500.0, 0.0, 0.0, 500.0, 0.0, 0.0, 0.0, 0.0, 0.0, false, false, 1000.0, 9000.0,
        );
        assert_eq!(s3.outcome, "aggro_retry");
        assert_eq!(s3.next_phase, "approach");

        let s4 = eval_pull_phase_step(
            "aggro", 500.0, 0.0, 0.0, 500.0, 0.0, 0.0, 0.0, 0.0, 0.0, true, false, 1000.0, 2000.0,
        );
        assert_eq!(s4.outcome, "aggro_confirmed_return_move");
        assert_eq!(s4.next_phase, "return");

        let s5 = eval_pull_phase_step(
            "return", 100.0, 0.0, 0.0, 120.0, 0.0, 0.0, 0.0, 0.0, 0.0, true, false, 1000.0, 2000.0,
        );
        assert_eq!(s5.outcome, "return_deliver");
        assert_eq!(s5.next_phase, "engage");
    }

    #[test]
    fn raid_combat_tank_and_minion_pickup() {
        let tanks = vec![
            RaidTankCandidate { actor_id: 1.0, role: "tank", is_helper: true },
            RaidTankCandidate { actor_id: 2.0, role: "tank", is_helper: false },
            RaidTankCandidate { actor_id: 3.0, role: "tank", is_helper: false },
        ];
        // Leader is helper (id 1) -> falls back to first non-helper tank (idx 1)
        assert_eq!(main_raid_tank_index(1.0, &tanks), Some(1));
        assert_eq!(main_raid_tank_index(3.0, &tanks), Some(2));

        let members = vec![
            RaidPickupMember {
                actor_id: 1.0, role: "tank", is_music_fighter: false, is_main_tank: true,
                is_player_leader: false, is_helper: false, casts: false, can_use_basic_action: true,
                can_move: true, has_aggression: true, aggression_usable: true, aggression_distance: 600.0,
                aggression_effect: "hate", aggression_skill_id: 28.0, x: 0.0, y: 0.0, z: 0.0,
            },
            RaidPickupMember {
                actor_id: 2.0, role: "healer", is_music_fighter: false, is_main_tank: false,
                is_player_leader: false, is_helper: false, casts: false, can_use_basic_action: true,
                can_move: true, has_aggression: false, aggression_usable: false, aggression_distance: 0.0,
                aggression_effect: "", aggression_skill_id: 0.0, x: 100.0, y: 0.0, z: 0.0,
            },
            RaidPickupMember {
                actor_id: 3.0, role: "buffer", is_music_fighter: true, is_main_tank: false,
                is_player_leader: false, is_helper: false, casts: false, can_use_basic_action: true,
                can_move: true, has_aggression: true, aggression_usable: true, aggression_distance: 600.0,
                aggression_effect: "hate", aggression_skill_id: 28.0, x: 200.0, y: 0.0, z: 0.0,
            },
        ];
        let targets = vec![
            RaidPickupTarget {
                id: 901.0, is_boss: false, alive: true, dest_id: 2.0, disabled: false, rooted: false,
                is_focus_minion: false, x: 150.0, y: 0.0, z: 0.0,
            },
        ];
        let res = raid_minion_pickup(1000.0, &members, &targets, &[]);
        assert_eq!(res, RaidPickupResult { member_index: Some(2), target_index: Some(0), prune_claims: true });

        // Active claim blocks pickup
        let claims = vec![RaidClaimEntry { key: "901:hate", until: 2000.0 }];
        let blocked = raid_minion_pickup(1000.0, &members, &targets, &claims);
        assert_eq!(blocked, RaidPickupResult { member_index: None, target_index: None, prune_claims: true });
    }

    #[test]
    fn raid_combat_recharge_and_healer() {
        let ranked = rank_recharge_candidates(
            true,
            &[
                RechargeCandidate { actor_id: 10.0, role: "mage", is_ranged: true, mp: 10.0, max_mp: 100.0, excluded: false },
                RechargeCandidate { actor_id: 11.0, role: "healer", is_ranged: true, mp: 19.0, max_mp: 100.0, excluded: false },
                RechargeCandidate { actor_id: 12.0, role: "healer", is_ranged: true, mp: 25.0, max_mp: 100.0, excluded: false },
            ],
        );
        assert_eq!(ranked, vec![1, 0]);

        let goals = recharge_approach_goals(
            Point3 { x: 0.0, y: 0.0, z: 0.0 },
            Point3 { x: 100.0, y: 0.0, z: 0.0 },
            Point3 { x: 700.0, y: 0.0, z: 0.0 },
            532.0,
            700.0,
            32.0,
        );
        assert_eq!(goals.len(), 3);
        assert_eq!(goals[0], Point3 { x: 200.0, y: 0.0, z: 0.0 });
        assert!(recharge_route_guard(
            true,
            Point3 { x: 100.0, y: 0.0, z: 0.0 },
            Point3 { x: 0.0, y: 0.0, z: 0.0 },
            700.0,
            true,
            &[Point3 { x: 200.0, y: 0.0, z: 0.0 }],
        ));

        let healer = eval_raid_healer_tick(
            true, true, true, 900.0, 1000.0, 0.7, 0.75, 600.0, 100.0, false, true, false,
            false, false, true, 500.0, 1000.0, false,
        );
        assert_eq!(healer.mode, "recovery");
        assert!(healer.should_sit);
    }

    #[test]
    fn awareness_threats_and_height_limits() {
        assert!(within_combat_height(100.0, 1300.0));
        assert!(!within_combat_height(100.0, 1301.0));
        assert!(within_party_defense_range(true, true, false, true, 0.0, 0.0, 0.0, 2500.0, 0.0, 1200.0));
        assert!(!within_party_defense_range(true, true, false, true, 0.0, 0.0, 0.0, 2500.0, 0.0, 1201.0));

        let members = vec![
            AwareMember { actor_id: 1.0, role: "dps", is_leader: true },
            AwareMember { actor_id: 2.0, role: "healer", is_leader: false },
            AwareMember { actor_id: 3.0, role: "tank", is_leader: false },
        ];
        let npcs = vec![
            AwarePartyNpc { id: 100.0, dest_id: 1.0, protected_raid: false, engaged_raid: false, is_raid_boss: false, disabled: false, attackable: true, dead: false },
            AwarePartyNpc { id: 101.0, dest_id: 2.0, protected_raid: false, engaged_raid: false, is_raid_boss: false, disabled: false, attackable: true, dead: false },
            AwarePartyNpc { id: 102.0, dest_id: 3.0, protected_raid: false, engaged_raid: false, is_raid_boss: false, disabled: false, attackable: true, dead: false },
        ];
        // Puller=3 wins over healer=2 wins over leader=1
        assert_eq!(pick_npc_threat(3.0, &members, &npcs), Some(2));
        // Without puller match, healer=2 wins over leader=1
        assert_eq!(pick_npc_threat(99.0, &members, &npcs), Some(1));

        assert_eq!(awareness_options_key(0.0, f64::NAN), "1500:1800");
        assert_eq!(awareness_max_age_ms(None), 150.0);
        assert_eq!(awareness_max_age_ms(Some(-5.0)), 0.0);
    }

    #[test]
    fn eval_raid_buff_plan_never_clears_excluded_members_pending_cast() {
        let base = RaidBuffMember {
            role: "buffer",
            is_music_fighter: false,
            is_player_leader: false,
            mp: 900.0,
            max_mp: 1000.0,
            casts: false,
            has_pending_support: true,
            pending_has_expires_at: true,
            pending_expires_at: 500.0, // expired vs now=1000
            can_cast: true,
            under_attack_by_id: false,
            anchor_has_incoming_heal: false,
        };
        let members = vec![
            // 0: tank (excluded) - expired pending MUST NOT be cleared
            RaidBuffMember { role: "tank", ..base.clone() },
            // 1: playerLeader (excluded) - expired pending MUST NOT be cleared
            RaidBuffMember { is_player_leader: true, ..base.clone() },
            // 2: healer with low MP (ineligible) - expired pending MUST NOT be cleared
            RaidBuffMember { role: "healer", mp: 100.0, ..base.clone() },
            // 3: healer under attack (ineligible) - expired pending MUST NOT be cleared
            RaidBuffMember { role: "healer", under_attack_by_id: true, ..base.clone() },
            // 4: eligible buffer currently casting - MUST NOT be cleared
            RaidBuffMember { casts: true, ..base.clone() },
            // 5: eligible buffer not casting with expired pending - MUST be cleared & ready
            base,
        ];
        let out = eval_raid_buff_plan(
            1000.0, false, true, "tank", true, 1000.0, 1000.0, None,
            0.7, 0.75, 0.4, Some(5), false, true, &members,
        );
        assert_eq!(out.clear_pending_indices, vec![5]);
        assert_eq!(out.ready_provider_indices, vec![5]);
        assert_eq!(out.regular_ready_indices, vec![5]);
        // Ineligible healers (2, 3) are excluded from support; only low-MP (2) is excluded from recovery_support
        assert_eq!(out.recovery_support_indices, vec![3, 4, 5]);
    }

    #[test]
    fn pull_batch_scores_and_ranks_all_candidates() {
        let ranked = score_and_rank_pull_targets(
            42.0,
            700.0,
            1000.0,
            400.0,
            1000.0,
            0.0,
            &[
                PullBatchCandidateIn {
                    raw_target_level: 44.0,
                    social_allies: 1.0,
                    target_id: 100.0,
                    loc_x: 1000.0,
                    loc_y: 1000.0,
                    loc_z: 0.0,
                    crowd_records: vec![
                        PullCrowdRecord { id: 100.0, x: 1000.0, y: 1000.0 },
                        PullCrowdRecord { id: 101.0, x: 1100.0, y: 1000.0 },
                    ],
                },
                PullBatchCandidateIn {
                    raw_target_level: 42.0,
                    social_allies: 0.0,
                    target_id: 200.0,
                    loc_x: 700.0,
                    loc_y: 1000.0,
                    loc_z: 0.0,
                    crowd_records: vec![PullCrowdRecord { id: 200.0, x: 700.0, y: 1000.0 }],
                },
            ],
        );
        assert_eq!(ranked.len(), 2);
        assert_eq!(ranked[0].index, 1);
        assert_eq!(ranked[1].index, 0);
        assert_eq!(ranked[1].score, 380.0);
    }
}
