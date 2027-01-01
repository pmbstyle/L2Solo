//! Pure-safe planning, normalization, formation geometry, loot routing,
//! party takeover eligibility, and party preset validation/audit logic.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

pub const DEFAULT_PARTY_DISTRIBUTION: f64 = 1.0;
pub const PARTY_LOOT_RADIUS: f64 = 2500.0;
pub const PARTY_GROUND_LOOT_LEASH_RADIUS: f64 = 1200.0;
pub const GROUND_LOOT_SCAN_INTERVAL_MS: f64 = 500.0;
pub const MAX_PARTY_MEMBERS: usize = 9;
pub const MAX_COMPANIONS: usize = MAX_PARTY_MEMBERS - 1;
pub const PARTY_POSITION_UPDATE_DISTANCE: f64 = 150.0;
pub const PARTY_MEMBER_UPDATE_INTERVAL_MS: f64 = 1000.0;
pub const DEFAULT_REGROUP_RADIUS: i32 = 50;
pub const MIN_REGROUP_RADIUS: i32 = 40;
pub const MAX_REGROUP_RADIUS: i32 = 150;
pub const REGROUP_TTL_MS: f64 = 20000.0;
pub const REGROUP_COMPLETE_DISTANCE: f64 = 55.0;
pub const MAX_SAFE_INT: f64 = 9_007_199_254_740_991.0;

const FORMATION_OFFSETS: [(f64, f64); 8] = [
    (-90.0, -70.0),
    (-90.0, 70.0),
    (-170.0, -120.0),
    (-170.0, 120.0),
    (-250.0, 0.0),
    (-250.0, -170.0),
    (-250.0, 170.0),
    (-330.0, 0.0),
];

const TANK_OFFSETS: [(f64, f64); 3] = [(90.0, 0.0), (45.0, -90.0), (45.0, 90.0)];
const DAGGER_OFFSETS: [(f64, f64); 2] = [(15.0, -125.0), (15.0, 125.0)];
const ARCHER_OFFSETS: [(f64, f64); 2] = [(-160.0, -135.0), (-160.0, 135.0)];
const MAGE_OFFSETS: [(f64, f64); 2] = [(-205.0, -95.0), (-205.0, 95.0)];
const HEALER_OFFSETS: [(f64, f64); 2] = [(-285.0, -70.0), (-285.0, 70.0)];
const BUFFER_OFFSETS: [(f64, f64); 2] = [(-330.0, 0.0), (-275.0, 145.0)];
const CRAFTER_OFFSETS: [(f64, f64); 2] = [(-250.0, 145.0), (-250.0, -145.0)];

#[inline]
fn cmp_f64_total(a: f64, b: f64) -> Ordering {
    if a == b {
        Ordering::Equal
    } else {
        a.total_cmp(&b)
    }
}

#[inline]
fn js_round(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let r = if x >= 0.0 {
        let f = x.floor();
        if x - f >= 0.5 {
            f + 1.0
        } else {
            f
        }
    } else {
        let c = x.ceil();
        if c - x > 0.5 {
            c - 1.0
        } else {
            c
        }
    };
    if r == 0.0 {
        0.0
    } else {
        r
    }
}

#[inline]
fn dist_sq_2d(ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    let dx = ax - bx;
    let dy = ay - by;
    (dx * dx) + (dy * dy)
}

#[inline]
fn is_safe_positive_int(v: f64) -> bool {
    v.is_finite() && v > 0.0 && v <= MAX_SAFE_INT && v.fract() == 0.0
}

#[inline]
fn role_offsets(role: &str) -> &'static [(f64, f64)] {
    match role {
        "tank" => &TANK_OFFSETS,
        "dagger" => &DAGGER_OFFSETS,
        "archer" => &ARCHER_OFFSETS,
        "mage" => &MAGE_OFFSETS,
        "healer" => &HEALER_OFFSETS,
        "buffer" => &BUFFER_OFFSETS,
        "crafter" => &CRAFTER_OFFSETS,
        _ => &FORMATION_OFFSETS,
    }
}

// ---------------------------------------------------------------------------
// 1. PartyCompanionService planning, settings, formation, loot & capacity
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct PartySettings {
    pub distribution: f64,
    pub movement_mode: String,
    pub combat_mode: String,
    pub pull_mode: String,
    pub puller_id: Option<f64>,
    pub loot_pickup_enabled: bool,
    pub item_last_loot_index: f64,
}

impl Default for PartySettings {
    fn default() -> Self {
        Self {
            distribution: DEFAULT_PARTY_DISTRIBUTION,
            movement_mode: "follow".to_string(),
            combat_mode: "assist".to_string(),
            pull_mode: "auto".to_string(),
            puller_id: None,
            loot_pickup_enabled: true,
            item_last_loot_index: -1.0,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct PartySettingsPatch {
    pub distribution: Option<f64>,
    pub movement_mode: Option<String>,
    pub combat_mode: Option<String>,
    pub pull_mode: Option<String>,
    pub has_puller_id: bool,
    pub puller_id: Option<f64>,
    pub loot_pickup_enabled: Option<bool>,
    pub item_last_loot_index: Option<f64>,
}

pub fn normalize_distribution(distribution: Option<f64>) -> f64 {
    match distribution {
        Some(v) if v.is_finite() => {
            if v == 0.0 {
                0.0
            } else {
                v
            }
        }
        _ => DEFAULT_PARTY_DISTRIBUTION,
    }
}

pub fn apply_settings_patch(current: &PartySettings, patch: &PartySettingsPatch) -> PartySettings {
    let mut next = current.clone();
    if let Some(d) = patch.distribution {
        next.distribution = d;
    }
    if let Some(ref m) = patch.movement_mode {
        next.movement_mode = m.clone();
    }
    if let Some(ref c) = patch.combat_mode {
        next.combat_mode = c.clone();
    }
    if let Some(ref p) = patch.pull_mode {
        next.pull_mode = p.clone();
    }
    if patch.has_puller_id {
        next.puller_id = patch.puller_id;
    }
    if let Some(l) = patch.loot_pickup_enabled {
        next.loot_pickup_enabled = l;
    }
    if let Some(idx) = patch.item_last_loot_index {
        next.item_last_loot_index = idx;
    }
    next
}

pub fn should_clear_puller_on_detach(
    pull_mode: &str,
    puller_id: Option<f64>,
    companion_id: Option<f64>,
) -> bool {
    if pull_mode != "bot" {
        return false;
    }
    let p_id = puller_id.unwrap_or(0.0);
    let c_id = companion_id.unwrap_or(f64::NAN);
    p_id == c_id
}

pub fn has_capacity(
    is_active_companion: bool,
    has_reservation: bool,
    is_command_party: bool,
    existing_count: u32,
    reservation_count: u32,
) -> bool {
    if is_active_companion || has_reservation {
        return true;
    }
    let total = existing_count.saturating_add(reservation_count) as usize;
    if is_command_party {
        total < MAX_PARTY_MEMBERS
    } else {
        total < MAX_COMPANIONS
    }
}

#[derive(Debug, Clone)]
pub struct RosterMemberCheck {
    pub has_actor: bool,
    pub online: bool,
    pub dead: bool,
    pub can_join_trade: bool,
    pub already_attached: bool,
    pub hot_competition_commit: bool,
    pub hot_background_party_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct CanAttachRosterInput {
    pub leader_has_actor: bool,
    pub leader_online: bool,
    pub leader_dead: bool,
    pub existing_member_count: u32,
    pub reservation_count: u32,
    pub has_duplicate_member: bool,
    pub expected_background_party_id: Option<String>,
    pub members: Vec<RosterMemberCheck>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationOutcome {
    pub ok: bool,
    pub reason: String,
}

pub fn can_attach_roster(input: &CanAttachRosterInput) -> ValidationOutcome {
    if !input.leader_has_actor || !input.leader_online || input.leader_dead {
        return ValidationOutcome {
            ok: false,
            reason: "player_unavailable".to_string(),
        };
    }
    if input.existing_member_count > 0 || input.reservation_count > 0 {
        return ValidationOutcome {
            ok: false,
            reason: "player_party_not_empty".to_string(),
        };
    }
    if input.members.len() < 2 || input.members.len() > MAX_COMPANIONS || input.has_duplicate_member
    {
        return ValidationOutcome {
            ok: false,
            reason: "invalid_party_roster".to_string(),
        };
    }
    for m in &input.members {
        if !m.has_actor || !m.online || m.dead {
            return ValidationOutcome {
                ok: false,
                reason: "party_member_unavailable".to_string(),
            };
        }
        if !m.can_join_trade {
            return ValidationOutcome {
                ok: false,
                reason: "party_trade_busy".to_string(),
            };
        }
        if m.already_attached {
            return ValidationOutcome {
                ok: false,
                reason: "party_member_already_attached".to_string(),
            };
        }
        if m.hot_competition_commit {
            return ValidationOutcome {
                ok: false,
                reason: "party_special_operation".to_string(),
            };
        }
        if let Some(ref expected) = input.expected_background_party_id {
            if m.hot_background_party_id.as_deref() != Some(expected.as_str()) {
                return ValidationOutcome {
                    ok: false,
                    reason: "party_roster_changed".to_string(),
                };
            }
        }
    }
    ValidationOutcome {
        ok: true,
        reason: "ready".to_string(),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MemberUpdateDecision {
    pub should_send: bool,
    pub next_last_update_at: Option<f64>,
    pub next_last_dead: Option<bool>,
}

pub fn should_update_member(
    force: bool,
    last_dead: Option<bool>,
    dead: bool,
    last_update_at: Option<f64>,
    now: f64,
) -> MemberUpdateDecision {
    let state_changed = last_dead.is_some_and(|prev| prev != dead);
    let last_at = last_update_at.unwrap_or(0.0);
    let due = (now - last_at) >= PARTY_MEMBER_UPDATE_INTERVAL_MS;
    if force || state_changed || due {
        MemberUpdateDecision {
            should_send: true,
            next_last_update_at: Some(now),
            next_last_dead: Some(dead),
        }
    } else {
        MemberUpdateDecision {
            should_send: false,
            next_last_update_at: last_update_at,
            next_last_dead: last_dead,
        }
    }
}

pub fn position_changed(
    prev_x: Option<f64>,
    prev_y: Option<f64>,
    prev_z: Option<f64>,
    next_x: f64,
    next_y: f64,
    next_z: f64,
) -> bool {
    let (Some(px), Some(py), Some(pz)) = (prev_x, prev_y, prev_z) else {
        return true;
    };
    let dx = next_x - px;
    let dy = next_y - py;
    let dz = next_z - pz;
    let threshold = PARTY_POSITION_UPDATE_DISTANCE * PARTY_POSITION_UPDATE_DISTANCE;
    (dx * dx) + (dy * dy) + (dz * dz) >= threshold
}

#[derive(Debug, Clone, PartialEq)]
pub struct FormationSlotResult {
    pub index: u32,
    pub role: String,
    pub loc_x: f64,
    pub loc_y: f64,
}

pub fn role_formation_slot(
    member_actor_ids: &[f64],
    member_roles: &[String],
    target_idx: Option<usize>,
    distinct: bool,
) -> FormationSlotResult {
    let count = member_actor_ids.len().min(member_roles.len());
    let index = target_idx.filter(|&i| i < count).unwrap_or(0);
    let role = target_idx
        .filter(|&i| i < count)
        .map(|i| member_roles[i].as_str())
        .unwrap_or("dps")
        .to_string();

    let ordinal = if let Some(t_idx) = target_idx.filter(|&i| i < count) {
        let mut same_role: Vec<(f64, usize)> = (0..count)
            .filter(|&i| member_roles[i] == role)
            .map(|i| (member_actor_ids[i], i))
            .collect();
        same_role.sort_by(|a, b| cmp_f64_total(a.0, b.0).then_with(|| a.1.cmp(&b.1)));
        same_role
            .iter()
            .position(|&(_, idx)| idx == t_idx)
            .unwrap_or(0)
    } else {
        0
    };

    let offsets = role_offsets(&role);
    let base = offsets[ordinal % offsets.len()];
    let row = if distinct { ordinal / offsets.len() } else { 0 };
    FormationSlotResult {
        index: index as u32,
        role,
        loc_x: base.0 - (110.0 * row as f64),
        loc_y: base.1,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Point3d {
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

pub fn formation_position(
    center_x: f64,
    center_y: f64,
    center_z: f64,
    offset_x: f64,
    offset_y: f64,
    head: f64,
    scale: f64,
) -> Point3d {
    let safe_head = if head.is_finite() { head } else { 0.0 };
    let radians = (safe_head / 65536.0) * std::f64::consts::PI * 2.0;
    let cos = radians.cos();
    let sin = radians.sin();
    Point3d {
        loc_x: js_round(center_x + scale * (offset_x * cos - offset_y * sin)),
        loc_y: js_round(center_y + scale * (offset_x * sin + offset_y * cos)),
        loc_z: center_z,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FormationTargetResult {
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
    pub slot: u32,
    pub regroup: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn formation_target(
    leader_x: f64,
    leader_y: f64,
    leader_z: f64,
    leader_head: f64,
    member_actor_ids: &[f64],
    member_roles: &[String],
    target_idx: Option<usize>,
    regroup_active: bool,
    regroup_radius: f64,
    regroup_member_count: u32,
) -> FormationTargetResult {
    let slot = role_formation_slot(member_actor_ids, member_roles, target_idx, false);
    if regroup_active {
        let count = regroup_member_count.max(1) as f64;
        let safe_head = if leader_head.is_finite() {
            leader_head
        } else {
            0.0
        };
        let angle = ((std::f64::consts::PI * 2.0) * (slot.index as f64) / count)
            + ((safe_head / 65536.0) * std::f64::consts::PI * 2.0);
        return FormationTargetResult {
            loc_x: js_round(leader_x + angle.cos() * regroup_radius),
            loc_y: js_round(leader_y + angle.sin() * regroup_radius),
            loc_z: leader_z,
            slot: slot.index,
            regroup: true,
        };
    }
    let pos = formation_position(
        leader_x,
        leader_y,
        leader_z,
        slot.loc_x,
        slot.loc_y,
        leader_head,
        1.0,
    );
    FormationTargetResult {
        loc_x: pos.loc_x,
        loc_y: pos.loc_y,
        loc_z: pos.loc_z,
        slot: slot.index,
        regroup: false,
    }
}

pub fn clamp_regroup_radius(requested: Option<f64>) -> i32 {
    let rounded = match requested {
        Some(v) if v.is_finite() => js_round(v) as i32,
        _ => DEFAULT_REGROUP_RADIUS,
    };
    rounded.clamp(MIN_REGROUP_RADIUS, MAX_REGROUP_RADIUS)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegroupEvalResult {
    pub active: bool,
    pub expired: bool,
    pub completed: bool,
}

pub fn eval_regroup(
    has_directive: bool,
    directive_active: bool,
    expires_at: f64,
    now: f64,
    member_distances: &[Option<f64>],
) -> RegroupEvalResult {
    if !has_directive {
        return RegroupEvalResult {
            active: false,
            expired: false,
            completed: false,
        };
    }
    let exp = if expires_at.is_finite() {
        expires_at
    } else {
        0.0
    };
    if exp <= now {
        return RegroupEvalResult {
            active: false,
            expired: true,
            completed: false,
        };
    }
    if !directive_active {
        return RegroupEvalResult {
            active: false,
            expired: false,
            completed: false,
        };
    }
    let complete = member_distances.is_empty()
        || member_distances
            .iter()
            .all(|d| matches!(d, Some(v) if v.is_finite() && *v <= REGROUP_COMPLETE_DISTANCE));
    if complete {
        RegroupEvalResult {
            active: false,
            expired: false,
            completed: true,
        }
    } else {
        RegroupEvalResult {
            active: true,
            expired: false,
            completed: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RegroupCandidate {
    pub actor_id: f64,
    pub owns_supply_errand: bool,
    pub is_merchant: bool,
    pub returns_by_itself: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RegroupPlanResult {
    pub ok: bool,
    pub reason: Option<String>,
    pub radius: i32,
    pub member_ids: Vec<f64>,
    pub affected_indices: Vec<u32>,
    pub deferred: u32,
    pub started_at: f64,
    pub expires_at: f64,
    pub requested_by: Option<f64>,
}

pub fn plan_regroup(
    has_leader: bool,
    leader_id: Option<f64>,
    now: f64,
    requested_radius: Option<f64>,
    requested_by: Option<f64>,
    candidates: &[RegroupCandidate],
) -> RegroupPlanResult {
    if !has_leader {
        return RegroupPlanResult {
            ok: false,
            reason: Some("missing_party_leader".to_string()),
            radius: DEFAULT_REGROUP_RADIUS,
            member_ids: Vec::new(),
            affected_indices: Vec::new(),
            deferred: 0,
            started_at: now,
            expires_at: now,
            requested_by: None,
        };
    }
    let mut all_count: u32 = 0;
    let mut member_ids = Vec::new();
    let mut affected_indices = Vec::new();
    for (idx, c) in candidates.iter().enumerate() {
        if c.owns_supply_errand {
            continue;
        }
        all_count += 1;
        if !c.is_merchant && !c.returns_by_itself {
            member_ids.push(c.actor_id);
            affected_indices.push(idx as u32);
        }
    }
    if affected_indices.is_empty() {
        return RegroupPlanResult {
            ok: false,
            reason: Some("no_party_companions".to_string()),
            radius: DEFAULT_REGROUP_RADIUS,
            member_ids: Vec::new(),
            affected_indices: Vec::new(),
            deferred: 0,
            started_at: now,
            expires_at: now,
            requested_by: None,
        };
    }
    let radius = clamp_regroup_radius(requested_radius);
    let deferred = all_count.saturating_sub(affected_indices.len() as u32);
    let req_by = requested_by.or(leader_id);
    RegroupPlanResult {
        ok: true,
        reason: None,
        radius,
        member_ids,
        affected_indices,
        deferred,
        started_at: now,
        expires_at: now + REGROUP_TTL_MS,
        requested_by: req_by,
    }
}

#[derive(Debug, Clone)]
pub struct HoldCandidate {
    pub plan: String,
    pub owns_supply_errand: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoldPlanResult {
    pub ok: bool,
    pub reason: Option<String>,
    pub affected_indices: Vec<u32>,
}

pub fn plan_hold(has_leader: bool, candidates: &[HoldCandidate]) -> HoldPlanResult {
    if !has_leader {
        return HoldPlanResult {
            ok: false,
            reason: Some("missing_party_leader".to_string()),
            affected_indices: Vec::new(),
        };
    }
    let mut affected_indices = Vec::new();
    for (idx, c) in candidates.iter().enumerate() {
        if c.owns_supply_errand {
            continue;
        }
        if matches!(c.plan.as_str(), "shopping" | "getting_buffed" | "merchant") {
            continue;
        }
        affected_indices.push(idx as u32);
    }
    if affected_indices.is_empty() {
        return HoldPlanResult {
            ok: false,
            reason: Some("no_party_companions".to_string()),
            affected_indices: Vec::new(),
        };
    }
    HoldPlanResult {
        ok: true,
        reason: None,
        affected_indices,
    }
}

pub fn next_turn_index(last_index: f64, can_receive: &[bool]) -> Option<usize> {
    let len = can_receive.len();
    if len == 0 {
        return None;
    }
    let last_i = if last_index.is_finite() {
        last_index.trunc() as isize
    } else {
        -1
    };
    let len_i = len as isize;
    for offset in 1..=len_i {
        let next_idx = ((last_i + offset) % len_i).rem_euclid(len_i) as usize;
        if can_receive[next_idx] {
            return Some(next_idx);
        }
    }
    None
}

pub fn adena_allocations(total_amount: f64, member_count: usize) -> Vec<f64> {
    let total = if total_amount.is_finite() && total_amount > 0.0 {
        total_amount.floor()
    } else {
        0.0
    };
    if total <= 0.0 || member_count == 0 {
        return Vec::new();
    }
    if member_count == 1 {
        return vec![total];
    }
    let count_f = member_count as f64;
    let share = (total / count_f).floor();
    let remainder = (total - (share * count_f)).max(0.0) as usize;
    let mut out = Vec::with_capacity(member_count);
    for idx in 0..member_count {
        let extra = if idx < remainder { 1.0 } else { 0.0 };
        let amount = share + extra;
        if amount > 0.0 {
            out.push(amount);
        }
    }
    out
}

#[derive(Debug, Clone)]
pub struct LootMemberInput {
    pub actor_id: f64,
    pub can_receive: bool,
    pub usefulness: f64,
}

#[derive(Debug, Clone)]
pub struct ResolveLootInput {
    pub self_id: f64,
    pub spoil: bool,
    pub looter_in_members: bool,
    pub distribution: f64,
    pub item_last_loot_index: f64,
    pub rand_unit: f64,
    pub has_agreement: bool,
    pub agreement_mode: Option<String>,
    pub agreement_spoil: Option<String>,
    pub help_funded: bool,
    pub help_item_id: Option<f64>,
    pub help_payer_id: Option<f64>,
    pub members: Vec<LootMemberInput>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolveLootResult {
    /// "looter" | "leader" | "member" | "null"
    pub target: String,
    pub member_index: Option<u32>,
    pub next_last_loot_index: Option<i32>,
}

fn pick_random_index(eligible: &[usize], rand_unit: f64) -> Option<usize> {
    if eligible.is_empty() {
        return None;
    }
    let u = if rand_unit.is_finite() {
        rand_unit.clamp(0.0, 0.999_999_999_999)
    } else {
        0.0
    };
    let pick = ((u * eligible.len() as f64).floor() as usize).min(eligible.len() - 1);
    Some(eligible[pick])
}

pub fn resolve_loot(input: &ResolveLootInput) -> ResolveLootResult {
    if input.members.len() <= 1 {
        return ResolveLootResult {
            target: "looter".to_string(),
            member_index: None,
            next_last_loot_index: None,
        };
    }

    let can_receive: Vec<bool> = input.members.iter().map(|m| m.can_receive).collect();
    let eligible: Vec<usize> = input
        .members
        .iter()
        .enumerate()
        .filter_map(|(i, m)| if m.can_receive { Some(i) } else { None })
        .collect();

    if input.has_agreement {
        if input.help_funded && input.help_item_id == Some(input.self_id) {
            if let Some(payer_id) = input.help_payer_id {
                if let Some(pos) = input.members.iter().position(|m| m.actor_id == payer_id) {
                    return ResolveLootResult {
                        target: "member".to_string(),
                        member_index: Some(pos as u32),
                        next_last_loot_index: None,
                    };
                }
            }
        }
        if input.spoil && input.agreement_spoil.as_deref() == Some("spoiler") {
            return ResolveLootResult {
                target: "looter".to_string(),
                member_index: None,
                next_last_loot_index: None,
            };
        }
        match input.agreement_mode.as_deref() {
            Some("turn") => {
                return match next_turn_index(input.item_last_loot_index, &can_receive) {
                    Some(idx) => ResolveLootResult {
                        target: "member".to_string(),
                        member_index: Some(idx as u32),
                        next_last_loot_index: Some(idx as i32),
                    },
                    None => ResolveLootResult {
                        target: "null".to_string(),
                        member_index: None,
                        next_last_loot_index: None,
                    },
                };
            }
            Some("random") => {
                return match pick_random_index(&eligible, input.rand_unit) {
                    Some(idx) => ResolveLootResult {
                        target: "member".to_string(),
                        member_index: Some(idx as u32),
                        next_last_loot_index: None,
                    },
                    None => ResolveLootResult {
                        target: "null".to_string(),
                        member_index: None,
                        next_last_loot_index: None,
                    },
                };
            }
            Some("need") => {
                if eligible.is_empty() {
                    return ResolveLootResult {
                        target: "null".to_string(),
                        member_index: None,
                        next_last_loot_index: None,
                    };
                }
                let mut best = f64::NEG_INFINITY;
                for &idx in &eligible {
                    let val = input.members[idx].usefulness;
                    let norm = if val.is_finite() { val } else { 0.0 };
                    if cmp_f64_total(norm, best) == Ordering::Greater {
                        best = norm;
                    }
                }
                let tied: Vec<usize> = eligible
                    .iter()
                    .copied()
                    .filter(|&idx| {
                        let val = input.members[idx].usefulness;
                        let norm = if val.is_finite() { val } else { 0.0 };
                        norm == best
                    })
                    .collect();
                return match pick_random_index(&tied, input.rand_unit) {
                    Some(idx) => ResolveLootResult {
                        target: "member".to_string(),
                        member_index: Some(idx as u32),
                        next_last_loot_index: None,
                    },
                    None => ResolveLootResult {
                        target: "null".to_string(),
                        member_index: None,
                        next_last_loot_index: None,
                    },
                };
            }
            _ => {}
        }
    }

    if input.distribution == 1.0 || input.distribution == 2.0 {
        return match pick_random_index(&eligible, input.rand_unit) {
            Some(idx) => ResolveLootResult {
                target: "member".to_string(),
                member_index: Some(idx as u32),
                next_last_loot_index: None,
            },
            None => ResolveLootResult {
                target: "null".to_string(),
                member_index: None,
                next_last_loot_index: None,
            },
        };
    }
    if input.distribution == 3.0 || input.distribution == 4.0 {
        return match next_turn_index(input.item_last_loot_index, &can_receive) {
            Some(idx) => ResolveLootResult {
                target: "member".to_string(),
                member_index: Some(idx as u32),
                next_last_loot_index: Some(idx as i32),
            },
            None => ResolveLootResult {
                target: "null".to_string(),
                member_index: None,
                next_last_loot_index: None,
            },
        };
    }

    ResolveLootResult {
        target: if input.looter_in_members {
            "looter".to_string()
        } else {
            "leader".to_string()
        },
        member_index: None,
        next_last_loot_index: None,
    }
}

#[derive(Debug, Clone)]
pub struct AvailableLootItemInput {
    pub id: f64,
    pub loc_x: f64,
    pub loc_y: f64,
    pub queued: bool,
    pub refused_for_current_bags: bool,
}

pub fn select_available_loot(
    leader_x: f64,
    leader_y: f64,
    members_xy: &[(f64, f64)],
    items: &[AvailableLootItemInput],
) -> Vec<u32> {
    let leash_sq = PARTY_GROUND_LOOT_LEASH_RADIUS * PARTY_GROUND_LOOT_LEASH_RADIUS;
    let mut selected: Vec<(f64, usize)> = items
        .iter()
        .enumerate()
        .filter(|(_, item)| {
            item.id.is_finite()
                && item.loc_x.is_finite()
                && item.loc_y.is_finite()
                && !item.queued
                && !item.refused_for_current_bags
                && dist_sq_2d(leader_x, leader_y, item.loc_x, item.loc_y) <= leash_sq
                && members_xy
                    .iter()
                    .any(|&(mx, my)| dist_sq_2d(mx, my, item.loc_x, item.loc_y) <= leash_sq)
        })
        .map(|(idx, item)| (item.id, idx))
        .collect();
    selected.sort_by(|a, b| cmp_f64_total(a.0, b.0).then_with(|| a.1.cmp(&b.1)));
    selected.into_iter().map(|(_, idx)| idx as u32).collect()
}

#[derive(Debug, Clone)]
pub struct LootPickerCandidate {
    pub actor_id: f64,
    pub loc_x: f64,
    pub loc_y: f64,
    pub eligible: bool,
    pub combat_allowed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RankedLootPickers {
    pub combat_indices: Vec<u32>,
    pub all_indices: Vec<u32>,
}

pub fn rank_ground_loot_pickers(
    item_x: f64,
    item_y: f64,
    in_combat: bool,
    candidates: &[LootPickerCandidate],
) -> RankedLootPickers {
    let mut eligible: Vec<(f64, f64, usize, bool)> = candidates
        .iter()
        .enumerate()
        .filter(|(_, c)| c.eligible && c.loc_x.is_finite() && c.loc_y.is_finite())
        .map(|(idx, c)| {
            (
                dist_sq_2d(c.loc_x, c.loc_y, item_x, item_y),
                c.actor_id,
                idx,
                c.combat_allowed,
            )
        })
        .collect();
    eligible.sort_by(|a, b| {
        cmp_f64_total(a.0, b.0)
            .then_with(|| cmp_f64_total(a.1, b.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    let combat_indices = if in_combat {
        eligible
            .iter()
            .filter(|e| e.3)
            .map(|e| e.2 as u32)
            .collect()
    } else {
        Vec::new()
    };
    let all_indices = eligible.into_iter().map(|e| e.2 as u32).collect();
    RankedLootPickers {
        combat_indices,
        all_indices,
    }
}

#[derive(Debug, Clone)]
pub struct PickupAttentionInput {
    pub pvp_defense: bool,
    pub actor_dead: bool,
    pub actor_casts: bool,
    pub pending_support_approach: bool,
    pub pending_support_cast_expires_at: f64,
    pub now: f64,
    pub any_member_dead: bool,
    pub plan: String,
    pub actor_id: f64,
    pub pull_phase: String,
    pub puller_id: f64,
    pub party_combat_active: bool,
    pub camp_threat: bool,
    pub can_loot_during_combat: bool,
}

#[inline]
pub fn is_active_puller(actor_id: f64, pull_phase: &str, puller_id: f64) -> bool {
    matches!(pull_phase, "approach" | "aggro" | "return") && actor_id == puller_id
}

#[inline]
pub fn is_transient_errand_plan(plan: &str) -> bool {
    matches!(plan, "getting_buffed" | "shopping" | "merchant")
}

pub fn pickup_needs_attention(input: &PickupAttentionInput) -> bool {
    input.pvp_defense
        || input.actor_dead
        || input.actor_casts
        || input.pending_support_approach
        || input.pending_support_cast_expires_at > input.now
        || input.any_member_dead
        || is_transient_errand_plan(&input.plan)
        || is_active_puller(input.actor_id, &input.pull_phase, input.puller_id)
        || ((input.party_combat_active || input.camp_threat) && !input.can_loot_during_combat)
}

#[derive(Debug, Clone)]
pub struct EvalPickupStepInput {
    pub can_pickup_loot: bool,
    pub has_active_cleanup_state: bool,
    pub has_picker: bool,
    pub queue_len: u32,
    pub in_progress: bool,
    pub running: bool,
    pub actor_hits: bool,
    pub actor_casts: bool,
    pub actor_pickin_up: bool,
    pub actor_seated: bool,
    pub pending_support_cast_expires_at: f64,
    pub now: f64,
    pub party_needs_attention: bool,
    pub invalid_pickup: bool,
    pub any_member_dead: bool,
    pub plan: String,
    pub actor_id: f64,
    pub pull_phase: String,
    pub puller_id: f64,
    pub item_valid_and_reachable: bool,
    pub in_combat: bool,
}

/// Action codes for `startQueuedGroundPickup`:
/// - `"return_false"`: do nothing, return false
/// - `"cancel_return_false"`: cancel ground pickup, return false
/// - `"keep_running"`: already running/hitting and valid, return true
/// - `"abort_return_false"`: stop in-progress pickup, shift if `drop_head`, return false
/// - `"drop_head_retry"`: item invalid/unreachable, shift queue and retry
/// - `"defer_return_false"`: released stale run, cannot start now, return false
/// - `"wait_swing"`: claimed head item, waiting for swing end, return true
/// - `"start_pickup"`: claimed head item, execute pickup now
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvalPickupStepResult {
    pub action: String,
    pub release_in_progress: bool,
    pub abort_automation: bool,
    pub drop_head: bool,
    pub set_combat_role: bool,
    pub stand_up: bool,
}

pub fn eval_pickup_step(input: &EvalPickupStepInput) -> EvalPickupStepResult {
    let noop = |action: &str| EvalPickupStepResult {
        action: action.to_string(),
        release_in_progress: false,
        abort_automation: false,
        drop_head: false,
        set_combat_role: false,
        stand_up: false,
    };

    if !input.can_pickup_loot {
        return noop(if input.has_active_cleanup_state {
            "cancel_return_false"
        } else {
            "return_false"
        });
    }
    if !input.has_picker || input.queue_len == 0 {
        return noop("return_false");
    }

    let mut release_in_progress = false;
    let mut abort_automation = false;
    if input.in_progress {
        if (input.running || input.actor_hits)
            && !input.party_needs_attention
            && !input.invalid_pickup
        {
            return noop("keep_running");
        }
        release_in_progress = true;
        abort_automation = input.running && !input.actor_casts;
        if input.party_needs_attention || input.invalid_pickup {
            return EvalPickupStepResult {
                action: "abort_return_false".to_string(),
                release_in_progress,
                abort_automation,
                drop_head: input.invalid_pickup,
                set_combat_role: false,
                stand_up: false,
            };
        }
    }

    if input.any_member_dead
        || is_transient_errand_plan(&input.plan)
        || is_active_puller(input.actor_id, &input.pull_phase, input.puller_id)
        || input.party_needs_attention
        || input.actor_casts
        || input.pending_support_cast_expires_at > input.now
        || input.actor_pickin_up
    {
        return EvalPickupStepResult {
            action: "defer_return_false".to_string(),
            release_in_progress,
            abort_automation,
            drop_head: false,
            set_combat_role: false,
            stand_up: false,
        };
    }

    if !input.item_valid_and_reachable {
        return EvalPickupStepResult {
            action: "drop_head_retry".to_string(),
            release_in_progress,
            abort_automation,
            drop_head: true,
            set_combat_role: false,
            stand_up: false,
        };
    }

    if input.actor_hits {
        return EvalPickupStepResult {
            action: "wait_swing".to_string(),
            release_in_progress,
            abort_automation,
            drop_head: false,
            set_combat_role: input.in_combat,
            stand_up: false,
        };
    }

    EvalPickupStepResult {
        action: "start_pickup".to_string(),
        release_in_progress,
        abort_automation,
        drop_head: false,
        set_combat_role: input.in_combat,
        stand_up: input.actor_seated,
    }
}

// ---------------------------------------------------------------------------
// 2. PlayerPartyTakeover eligibility, intent matching & restoration validation
// ---------------------------------------------------------------------------

#[inline]
fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Matches the exact English join-request patterns from `PlayerPartyTakeover.isJoinRequest`:
/// - `\b(?:can|could|may)\s+i\s+join(?:\s+(?:you\s+guys|you|(?:your|the|this)\s+(?:party|group|team)))?\b`
/// - `\b(?:let|add|take|invite)\s+me\s+(?:join|into|to)\s+(?:your|the|this)\s+(?:party|group|team)\b`
/// - `\bcan\s+i\s+party\s+with\s+you\b`
pub fn is_join_request(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let bytes = lower.as_bytes();

    // Walk every word-boundary start in ASCII (non-ASCII bytes are treated as non-word like JS `\b`).
    let mut starts = Vec::new();
    for i in 0..bytes.len() {
        if is_word_byte(bytes[i]) && (i == 0 || !is_word_byte(bytes[i - 1])) {
            starts.push(i);
        }
    }

    fn read_word(bytes: &[u8], pos: usize) -> Option<(&[u8], usize)> {
        if pos >= bytes.len() || !is_word_byte(bytes[pos]) {
            return None;
        }
        let mut end = pos;
        while end < bytes.len() && is_word_byte(bytes[end]) {
            end += 1;
        }
        Some((&bytes[pos..end], end))
    }

    fn skip_ws(bytes: &[u8], mut pos: usize) -> Option<usize> {
        let start = pos;
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos > start {
            Some(pos)
        } else {
            None
        }
    }

    for start in starts {
        let Some((w1, p1)) = read_word(bytes, start) else {
            continue;
        };
        let Some(p2) = skip_ws(bytes, p1) else {
            continue;
        };
        let Some((w2, p3)) = read_word(bytes, p2) else {
            continue;
        };

        // Pattern 1 & 3: (can|could|may) \s+ i \s+ (join | party)
        if matches!(w1, b"can" | b"could" | b"may") && w2 == b"i" {
            if let Some(p4) = skip_ws(bytes, p3) {
                if let Some((w3, _p5)) = read_word(bytes, p4) {
                    if w3 == b"join" {
                        // Optional suffix doesn't restrict match since JS regex has `?...`
                        // and `join` itself already ends at a `\b`.
                        return true;
                    }
                    if w1 == b"can" && w3 == b"party" {
                        if let Some(p6) = skip_ws(bytes, _p5) {
                            if let Some((w4, p7)) = read_word(bytes, p6) {
                                if w4 == b"with" {
                                    if let Some(p8) = skip_ws(bytes, p7) {
                                        if let Some((w5, _)) = read_word(bytes, p8) {
                                            if w5 == b"you" {
                                                return true;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // Pattern 2: (let|add|take|invite) \s+ me \s+ (join|into|to) \s+ (your|the|this) \s+ (party|group|team)
        if matches!(w1, b"let" | b"add" | b"take" | b"invite") && w2 == b"me" {
            if let Some(p4) = skip_ws(bytes, p3) {
                if let Some((w3, p5)) = read_word(bytes, p4) {
                    if matches!(w3, b"join" | b"into" | b"to") {
                        if let Some(p6) = skip_ws(bytes, p5) {
                            if let Some((w4, p7)) = read_word(bytes, p6) {
                                if matches!(w4, b"your" | b"the" | b"this") {
                                    if let Some(p8) = skip_ws(bytes, p7) {
                                        if let Some((w5, _)) = read_word(bytes, p8) {
                                            if matches!(w5, b"party" | b"group" | b"team") {
                                                return true;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    false
}

pub fn takeover_rejection_reply(reason: &str) -> &'static str {
    match reason {
        "player_unavailable" => "I cannot add you while you are dead or offline.",
        "player_party_not_empty" => {
            "You already have a bot party. Make room before taking over our group."
        }
        "target_not_in_autonomous_party" => "I am not in an autonomous party you can join.",
        "party_not_available" => "Our party is not available anymore.",
        "invalid_party_roster" => "Our roster is not in a safe state to hand over.",
        "party_roster_changed" => "Our roster changed while we were deciding. Ask again.",
        "party_member_unavailable" => {
            "One of us is unavailable, so we cannot hand over the party safely."
        }
        "party_member_already_attached" => "One of us already joined another leader.",
        "party_special_operation" => {
            "We are committed to a special operation and cannot change leaders now."
        }
        "party_busy" => "We are in the middle of a special operation. Ask again later.",
        "level_mismatch" => {
            "The level spread is too wide for everyone to share experience, so we will pass."
        }
        "relationship_hostile" => "Someone in the party does not trust you enough to accept.",
        "recently_abandoned" => {
            "Someone in the party remembers being abandoned. Not this time."
        }
        "activation_failed" => "We agreed, but the whole party could not reach you safely.",
        "party_changed" => "The party changed while we were deciding. Ask again.",
        "member_changed" => "One of us changed state while we were deciding. Ask again.",
        "party_membership_changed" => {
            "Our roster changed while we were deciding. Ask again."
        }
        "persistence_failed" => {
            "We could not transfer party ownership safely. Ask again in a moment."
        }
        _ => "We cannot accept you into this party right now.",
    }
}

pub fn is_active_competition(has_wait: bool, wait_until: Option<f64>, now: f64) -> bool {
    if !has_wait {
        return false;
    }
    let until = wait_until.unwrap_or(0.0);
    until <= 0.0 || until > now
}

#[derive(Debug, Clone)]
pub struct MemberSpecialOpInput {
    pub valid: bool,
    pub character_id: f64,
    pub party_id: Option<String>,
    pub hp: f64,
    pub travel: bool,
    pub pvp_encounter: bool,
    pub has_competition_wait: bool,
    pub competition_wait_until: Option<f64>,
    pub supply_errand: bool,
    pub warehouse_workflow: bool,
    pub craft_shop: bool,
    pub activity: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TakeoverPrecheckInput {
    pub now: f64,
    pub player_has_actor: bool,
    pub player_online: bool,
    pub player_dead: bool,
    pub player_existing_companions: u32,
    pub party_id: Option<String>,
    pub party_status: Option<String>,
    pub party_member_ids: Vec<f64>,
    pub party_travel: bool,
    pub party_pvp_encounter: bool,
    pub party_has_competition_wait: bool,
    pub party_competition_wait_until: Option<f64>,
    pub party_raid_encounter: bool,
    pub party_clan_operation: bool,
    pub objective_source_kind: Option<String>,
    pub objective_has_raid_boss: bool,
    pub objective_kind: Option<String>,
    pub states: Vec<MemberSpecialOpInput>,
}

pub fn is_special_operation(input: &TakeoverPrecheckInput) -> bool {
    if input.party_travel
        || input.party_pvp_encounter
        || is_active_competition(
            input.party_has_competition_wait,
            input.party_competition_wait_until,
            input.now,
        )
        || input.party_raid_encounter
        || input.party_clan_operation
        || input.objective_source_kind.as_deref() == Some("raid")
        || input.objective_has_raid_boss
        || matches!(input.objective_kind.as_deref(), Some("raid" | "pvp"))
    {
        return true;
    }
    input.states.iter().any(|s| {
        s.travel
            || s.pvp_encounter
            || is_active_competition(s.has_competition_wait, s.competition_wait_until, input.now)
            || s.supply_errand
            || s.warehouse_workflow
            || s.craft_shop
            || matches!(
                s.activity.as_deref(),
                Some("dead" | "merchant" | "crafting" | "shopping" | "traveling" | "pk_hunting")
            )
    })
}

/// The social decision in PlayerPartyTakeover uses the marginal bonus
/// from the JS world's PartyRewardMath. This only governs invitations.
/// Actual C4 awards use the server's own XP/SP rules.
pub fn takeover_levels_compatible(levels: &[i32]) -> bool {
    const BONUS: [f64; MAX_PARTY_MEMBERS] = [1.0, 1.30, 1.39, 1.50, 1.54, 1.58, 1.63, 1.67, 1.71];
    if !(3..=MAX_PARTY_MEMBERS).contains(&levels.len()) {
        return false;
    }
    let n = levels.len();
    let mut sum = 0.;
    let mut lowest = f64::INFINITY;
    for &level in levels {
        let weight = f64::from(level.max(1)).powi(2);
        sum += weight;
        lowest = lowest.min(weight);
    }
    lowest >= sum * (1. - 1. / (1. + BONUS[n - 1] - BONUS[n - 2]))
}

pub fn evaluate_takeover_prechecks(input: &TakeoverPrecheckInput) -> Option<String> {
    if !input.player_has_actor || !input.player_online || input.player_dead {
        return Some("player_unavailable".to_string());
    }
    if input.player_existing_companions > 0 {
        return Some("player_party_not_empty".to_string());
    }
    if !matches!(input.party_status.as_deref(), Some("active" | "hot")) {
        return Some("party_not_available".to_string());
    }
    let ids = &input.party_member_ids;
    if ids.len() < 2 || ids.len() > MAX_COMPANIONS {
        return Some("invalid_party_roster".to_string());
    }
    let mut id_set = HashSet::with_capacity(ids.len());
    for &id in ids {
        let key = id.to_bits();
        if !id_set.insert(key) {
            return Some("invalid_party_roster".to_string());
        }
    }
    if input.states.len() != ids.len() {
        return Some("party_roster_changed".to_string());
    }
    let expected_party_id = input.party_id.as_deref();
    for s in &input.states {
        if !s.valid
            || !ids.contains(&s.character_id)
            || s.party_id.as_deref() != expected_party_id
            || !s.hp.is_finite()
            || s.hp <= 0.0
        {
            return Some("party_roster_changed".to_string());
        }
    }
    if is_special_operation(input) {
        return Some("party_busy".to_string());
    }
    None
}

#[derive(Debug, Clone)]
pub struct TakeoverRecordInput {
    pub party_id: Option<String>,
    pub player_id: Option<f64>,
}

pub fn validate_restoration_target(
    player_id: f64,
    records: &[TakeoverRecordInput],
) -> Option<String> {
    if !player_id.is_finite() || player_id == 0.0 || records.len() < 2 {
        return None;
    }
    let party_id = records[0].party_id.as_deref().unwrap_or("");
    if party_id.is_empty() {
        return None;
    }
    if records.iter().any(|r| {
        r.party_id.as_deref().unwrap_or("") != party_id || r.player_id.unwrap_or(0.0) != player_id
    }) {
        return None;
    }
    Some(party_id.to_string())
}

// ---------------------------------------------------------------------------
// 3. PlayerPartyPreset normalization, conflict checking & restoration audit
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct PresetMember {
    pub id: f64,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PresetAdditionalGroup {
    pub leader_id: f64,
    pub members: Vec<PresetMember>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NormalizedPreset {
    pub version: u32,
    pub main: Vec<PresetMember>,
    pub additional: Vec<PresetAdditionalGroup>,
}

#[derive(Debug, Clone)]
pub struct RawPresetMember {
    pub id: Option<f64>,
    pub name: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RawPresetAdditionalGroup {
    pub leader_id: Option<f64>,
    pub members: Option<Vec<RawPresetMember>>,
}

#[derive(Debug, Clone)]
pub struct RawPresetInput {
    pub valid_root: bool,
    pub version: Option<f64>,
    pub main: Option<Vec<RawPresetMember>>,
    pub additional: Option<Vec<RawPresetAdditionalGroup>>,
}

const INVALID_PRESET_MSG: &str = "Invalid saved party composition. Use .partysave again.";

fn normalize_members(
    rows: Option<&[RawPresetMember]>,
    max_len: usize,
    seen: &mut HashSet<u64>,
) -> Result<Vec<PresetMember>, &'static str> {
    let Some(rows) = rows else {
        return Err(INVALID_PRESET_MSG);
    };
    if rows.is_empty() || rows.len() > max_len {
        return Err(INVALID_PRESET_MSG);
    }
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let Some(id) = row.id else {
            return Err(INVALID_PRESET_MSG);
        };
        if !is_safe_positive_int(id) {
            return Err(INVALID_PRESET_MSG);
        }
        let key = (id as u64).to_owned();
        if !seen.insert(key) {
            return Err(INVALID_PRESET_MSG);
        }
        let name = match &row.name {
            Some(n) => n.clone(),
            None => format!("#{}", id as u64),
        };
        out.push(PresetMember { id, name });
    }
    Ok(out)
}

pub fn normalize_preset(
    input: &RawPresetInput,
    owner_id: f64,
) -> Result<NormalizedPreset, &'static str> {
    if !input.valid_root || input.version != Some(1.0) {
        return Err(INVALID_PRESET_MSG);
    }
    let Some(ref additional_raw) = input.additional else {
        return Err(INVALID_PRESET_MSG);
    };
    let mut seen = HashSet::new();
    if is_safe_positive_int(owner_id) {
        seen.insert(owner_id as u64);
    } else if owner_id.is_finite() {
        seen.insert(owner_id.to_bits());
    }
    let main = normalize_members(input.main.as_deref(), 8, &mut seen)?;
    let mut additional = Vec::with_capacity(additional_raw.len());
    for group in additional_raw {
        let roster = normalize_members(group.members.as_deref(), 9, &mut seen)?;
        let Some(leader_id) = group.leader_id else {
            return Err(INVALID_PRESET_MSG);
        };
        if !roster.iter().any(|m| m.id == leader_id) {
            return Err(INVALID_PRESET_MSG);
        }
        additional.push(PresetAdditionalGroup {
            leader_id,
            members: roster,
        });
    }
    Ok(NormalizedPreset {
        version: 1,
        main,
        additional,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchGroupResult {
    pub group_index: Option<u32>,
    pub conflict: bool,
}

pub fn match_additional_group(groups: &[Vec<f64>], wanted_ids: &[f64]) -> MatchGroupResult {
    let wanted: HashSet<u64> = wanted_ids.iter().map(|id| id.to_bits()).collect();
    let mut matches = Vec::new();
    for (idx, roster) in groups.iter().enumerate() {
        if roster.iter().any(|id| wanted.contains(&id.to_bits())) {
            matches.push(idx);
        }
    }
    let conflict = matches.len() > 1
        || matches.iter().any(|&idx| {
            groups[idx]
                .iter()
                .any(|id| !wanted.contains(&id.to_bits()))
        });
    MatchGroupResult {
        group_index: if conflict {
            None
        } else {
            matches.first().map(|&idx| idx as u32)
        },
        conflict,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PresetPartyDescription {
    pub name: String,
    pub leader_name: String,
    pub expected: u32,
    pub missing: Vec<PresetMember>,
}

pub fn describe_preset(
    leader_name: &str,
    roster: &NormalizedPreset,
    main_present_ids: &[f64],
    groups: &[Vec<f64>],
) -> Vec<PresetPartyDescription> {
    let describe_one =
        |name: String, l_name: String, members: &[PresetMember], present: &[f64], extra: u32| {
            let present_set: HashSet<u64> = present.iter().map(|id| id.to_bits()).collect();
            let missing = members
                .iter()
                .filter(|m| !present_set.contains(&m.id.to_bits()))
                .cloned()
                .collect();
            PresetPartyDescription {
                name,
                leader_name: l_name,
                expected: members.len() as u32 + extra,
                missing,
            }
        };

    let mut out = Vec::with_capacity(1 + roster.additional.len());
    out.push(describe_one(
        "Main".to_string(),
        leader_name.to_string(),
        &roster.main,
        main_present_ids,
        1,
    ));
    for (index, saved) in roster.additional.iter().enumerate() {
        let wanted: Vec<f64> = saved.members.iter().map(|m| m.id).collect();
        let matched = match_additional_group(groups, &wanted);
        let present = matched
            .group_index
            .map(|idx| groups[idx as usize].as_slice())
            .unwrap_or(&[]);
        let leader = saved
            .members
            .iter()
            .find(|m| m.id == saved.leader_id)
            .map(|m| m.name.clone())
            .unwrap_or_default();
        out.push(describe_one(
            format!("Party {}", index + 1),
            leader,
            &saved.members,
            present,
            0,
        ));
    }
    out
}

#[derive(Debug, Clone)]
pub struct ExistingGroupInput {
    pub current_and_assigned: bool,
    pub member_ids: Vec<f64>,
}

pub fn validate_existing_groups(
    main_present_ids: &[f64],
    groups: &[ExistingGroupInput],
    roster: &NormalizedPreset,
) -> Result<Vec<Option<u32>>, &'static str> {
    let wanted_main: HashSet<u64> = roster.main.iter().map(|m| m.id.to_bits()).collect();
    if main_present_ids
        .iter()
        .any(|id| !wanted_main.contains(&id.to_bits()))
    {
        return Err(
            "The main party has members outside the saved composition. Remove them before .partyrestore.",
        );
    }
    if groups.iter().any(|g| !g.current_and_assigned) {
        return Err("An additional party is still assembling. Try .partyrestore again.");
    }
    if groups.iter().any(|g| {
        g.member_ids
            .iter()
            .any(|id| wanted_main.contains(&id.to_bits()))
    }) {
        return Err(
            "A saved main-party member is in an additional party. Remove that member before .partyrestore.",
        );
    }
    let group_rosters: Vec<Vec<f64>> = groups.iter().map(|g| g.member_ids.clone()).collect();
    let main_set: HashSet<u64> = main_present_ids.iter().map(|id| id.to_bits()).collect();
    let mut matched = Vec::with_capacity(roster.additional.len());
    for saved in &roster.additional {
        let wanted: Vec<f64> = saved.members.iter().map(|m| m.id).collect();
        if wanted.iter().any(|id| main_set.contains(&id.to_bits())) {
            return Err(
                "A saved additional-party member is in the main party. Remove that member before .partyrestore.",
            );
        }
        let res = match_additional_group(&group_rosters, &wanted);
        if res.conflict {
            return Err(
                "Current additional parties conflict with the saved composition. Adjust them before .partyrestore.",
            );
        }
        matched.push(res.group_index);
    }
    Ok(matched)
}

#[derive(Debug, Clone, PartialEq)]
pub struct UnavailablePresetMember {
    pub id: f64,
    pub name: String,
    pub reason: String,
}

#[derive(Debug, Clone)]
pub struct RestorationGroupInput {
    pub present: bool,
    pub number: u32,
    pub owner_id: f64,
    pub member_ids: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RestoredGroupSummary {
    pub number: u32,
    pub leader_id: f64,
    pub count: u32,
    pub expected: u32,
    pub complete: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RestorationAuditResult {
    pub complete: bool,
    pub main_count: u32,
    pub additional: Vec<RestoredGroupSummary>,
    pub unavailable: Vec<UnavailablePresetMember>,
    pub messages: Vec<String>,
}

pub fn audit_restoration(
    roster: &NormalizedPreset,
    main_present_ids: &[f64],
    groups: &[RestorationGroupInput],
    pre_unavailable: &[UnavailablePresetMember],
    resolved_names: &[(f64, String)],
) -> RestorationAuditResult {
    let names: HashMap<u64, &str> = resolved_names
        .iter()
        .map(|(id, name)| (id.to_bits(), name.as_str()))
        .collect();
    let mut unavailable = pre_unavailable.to_vec();
    let push_missing = |unavail: &mut Vec<UnavailablePresetMember>, m: &PresetMember, reason: &str| {
        if !unavail.iter().any(|e| e.id == m.id) {
            let name = names
                .get(&m.id.to_bits())
                .map(|s| (*s).to_string())
                .unwrap_or_else(|| m.name.clone());
            unavail.push(UnavailablePresetMember {
                id: m.id,
                name,
                reason: reason.to_string(),
            });
        }
    };

    let main_set: HashSet<u64> = main_present_ids.iter().map(|id| id.to_bits()).collect();
    let mut present: HashSet<u64> = HashSet::new();
    for m in &roster.main {
        if main_set.contains(&m.id.to_bits()) {
            present.insert(m.id.to_bits());
        } else {
            push_missing(&mut unavailable, m, "party_changed");
        }
    }
    let main_count = present.len() as u32;

    let mut restored = Vec::new();
    for (idx, saved) in roster.additional.iter().enumerate() {
        let group = groups.get(idx).filter(|g| g.present);
        let Some(group) = group else {
            for m in &saved.members {
                push_missing(&mut unavailable, m, "party_unavailable");
            }
            continue;
        };
        let group_set: HashSet<u64> = group.member_ids.iter().map(|id| id.to_bits()).collect();
        let mut count: u32 = 0;
        let expected = saved.members.len() as u32;
        for m in &saved.members {
            if group_set.contains(&m.id.to_bits()) {
                present.insert(m.id.to_bits());
                count += 1;
            } else {
                push_missing(&mut unavailable, m, "party_changed");
            }
        }
        let complete = count == expected
            && group.member_ids.len() as u32 == expected
            && group.owner_id == saved.leader_id;
        restored.push(RestoredGroupSummary {
            number: group.number,
            leader_id: saved.leader_id,
            count,
            expected,
            complete,
        });
    }

    let still_unavailable: Vec<UnavailablePresetMember> = unavailable
        .into_iter()
        .filter(|m| !present.contains(&m.id.to_bits()))
        .collect();
    let complete = main_count as usize == roster.main.len()
        && main_present_ids.len() == roster.main.len()
        && restored.len() == roster.additional.len()
        && restored.iter().all(|g| g.complete);

    let missing_ids: HashSet<u64> = still_unavailable.iter().map(|m| m.id.to_bits()).collect();
    let mut messages = Vec::new();
    let report_missing = |messages: &mut Vec<String>, label: &str, members: &[PresetMember]| {
        let missing_names: Vec<&str> = members
            .iter()
            .filter(|m| missing_ids.contains(&m.id.to_bits()))
            .map(|m| {
                names
                    .get(&m.id.to_bits())
                    .copied()
                    .unwrap_or(m.name.as_str())
            })
            .collect();
        if !missing_names.is_empty() {
            messages.push(format!(
                "{label} unavailable: {}. Use .partyrestore to retry.",
                missing_names.join(", ")
            ));
        }
    };

    messages.push(format!(
        "Main party: {}/{}.",
        main_count + 1,
        roster.main.len() + 1
    ));
    report_missing(&mut messages, "Main party", &roster.main);
    for saved in &roster.additional {
        let result = restored.iter().find(|g| g.leader_id == saved.leader_id);
        let leader_fallback = saved
            .members
            .iter()
            .find(|m| m.id == saved.leader_id)
            .map(|m| m.name.as_str())
            .unwrap_or("");
        let label = match result {
            Some(r) => format!("Additional party {}", r.number),
            None => {
                let leader_name = names
                    .get(&saved.leader_id.to_bits())
                    .copied()
                    .unwrap_or(leader_fallback);
                format!("Additional party ({leader_name})")
            }
        };
        let count = result.map(|r| r.count).unwrap_or(0);
        messages.push(format!("{label}: {count}/{}.", saved.members.len()));
        report_missing(&mut messages, &label, &saved.members);
    }
    if still_unavailable.is_empty() && !complete {
        messages.push(
            "Party composition changed during assembly. Use .partyrestore to retry.".to_string(),
        );
    }

    RestorationAuditResult {
        complete,
        main_count,
        additional: restored,
        unavailable: still_unavailable,
        messages,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formation_position_matches_c4_heading_and_js_round() {
        let pos = formation_position(1000.0, 2000.0, -3000.0, -90.0, -70.0, 16384.0, 1.0);
        assert_eq!(
            pos,
            Point3d {
                loc_x: 1070.0,
                loc_y: 1910.0,
                loc_z: -3000.0
            }
        );

        let tank_pos = formation_position(1000.0, 2000.0, -3000.0, 90.0, 0.0, 16384.0, 1.0);
        assert_eq!(
            tank_pos,
            Point3d {
                loc_x: 1000.0,
                loc_y: 2090.0,
                loc_z: -3000.0
            }
        );

        assert_eq!(js_round(0.5), 1.0);
        assert_eq!(js_round(-0.5), 0.0);
        assert_eq!(js_round(-1.5), -1.0);
    }

    #[test]
    fn role_formation_slot_distinct_and_non_distinct() {
        let ids = vec![30.0, 10.0, 20.0, 40.0];
        let roles = vec![
            "tank".to_string(),
            "tank".to_string(),
            "tank".to_string(),
            "tank".to_string(),
        ];
        // Sorted by actor id: 10(idx 1 -> 0), 20(idx 2 -> 1), 30(idx 0 -> 2), 40(idx 3 -> 3)
        let s3 = role_formation_slot(&ids, &roles, Some(3), true);
        assert_eq!(s3.index, 3);
        assert_eq!(s3.role, "tank");
        assert_eq!(s3.loc_x, 90.0 - 110.0);
        assert_eq!(s3.loc_y, 0.0);

        let s3_flat = role_formation_slot(&ids, &roles, Some(3), false);
        assert_eq!(s3_flat.loc_x, 90.0);
        assert_eq!(s3_flat.loc_y, 0.0);
    }

    #[test]
    fn regroup_target_and_planning() {
        let target = formation_target(
            0.0,
            0.0,
            0.0,
            0.0,
            &[1.0, 2.0],
            &["dps".to_string(), "dps".to_string()],
            Some(1),
            true,
            50.0,
            2,
        );
        assert!(target.regroup);
        assert_eq!(target.slot, 1);
        assert_eq!(target.loc_x, -50.0);
        assert_eq!(target.loc_y, 0.0);

        let plan = plan_regroup(
            true,
            Some(100.0),
            1000.0,
            Some(20.0),
            None,
            &[
                RegroupCandidate {
                    actor_id: 1.0,
                    owns_supply_errand: false,
                    is_merchant: false,
                    returns_by_itself: false,
                },
                RegroupCandidate {
                    actor_id: 2.0,
                    owns_supply_errand: false,
                    is_merchant: true,
                    returns_by_itself: false,
                },
                RegroupCandidate {
                    actor_id: 3.0,
                    owns_supply_errand: true,
                    is_merchant: false,
                    returns_by_itself: false,
                },
            ],
        );
        assert!(plan.ok);
        assert_eq!(plan.radius, MIN_REGROUP_RADIUS);
        assert_eq!(plan.member_ids, vec![1.0]);
        assert_eq!(plan.deferred, 1);
        assert_eq!(plan.expires_at, 21000.0);
    }

    #[test]
    fn loot_resolution_and_adena_split() {
        assert_eq!(adena_allocations(10.0, 3), vec![4.0, 3.0, 3.0]);
        assert_eq!(adena_allocations(1001.0, 3), vec![334.0, 334.0, 333.0]);
        assert!(adena_allocations(0.0, 3).is_empty());

        let need_res = resolve_loot(&ResolveLootInput {
            self_id: 1869.0,
            spoil: false,
            looter_in_members: true,
            distribution: 1.0,
            item_last_loot_index: -1.0,
            rand_unit: 0.0,
            has_agreement: true,
            agreement_mode: Some("need".to_string()),
            agreement_spoil: None,
            help_funded: false,
            help_item_id: None,
            help_payer_id: None,
            members: vec![
                LootMemberInput {
                    actor_id: 1.0,
                    can_receive: true,
                    usefulness: 0.0,
                },
                LootMemberInput {
                    actor_id: 2.0,
                    can_receive: true,
                    usefulness: 5.0,
                },
            ],
        });
        assert_eq!(need_res.target, "member");
        assert_eq!(need_res.member_index, Some(1));

        let turn_res = resolve_loot(&ResolveLootInput {
            self_id: 1864.0,
            spoil: false,
            looter_in_members: true,
            distribution: 3.0,
            item_last_loot_index: 0.0,
            rand_unit: 0.0,
            has_agreement: false,
            agreement_mode: None,
            agreement_spoil: None,
            help_funded: false,
            help_item_id: None,
            help_payer_id: None,
            members: vec![
                LootMemberInput {
                    actor_id: 1.0,
                    can_receive: true,
                    usefulness: 0.0,
                },
                LootMemberInput {
                    actor_id: 2.0,
                    can_receive: true,
                    usefulness: 0.0,
                },
            ],
        });
        assert_eq!(turn_res.member_index, Some(1));
        assert_eq!(turn_res.next_last_loot_index, Some(1));
    }

    #[test]
    fn ground_loot_ranking_total_order_and_step() {
        let items = vec![
            AvailableLootItemInput {
                id: 500004.0,
                loc_x: 130.0,
                loc_y: 200.0,
                queued: false,
                refused_for_current_bags: false,
            },
            AvailableLootItemInput {
                id: 500002.0,
                loc_x: 120.0,
                loc_y: 200.0,
                queued: false,
                refused_for_current_bags: false,
            },
            AvailableLootItemInput {
                id: 500003.0,
                loc_x: 5000.0,
                loc_y: 200.0,
                queued: false,
                refused_for_current_bags: false,
            },
        ];
        assert_eq!(
            select_available_loot(100.0, 200.0, &[(100.0, 200.0)], &items),
            vec![1, 0]
        );

        let ranked = rank_ground_loot_pickers(
            100.0,
            200.0,
            true,
            &[
                LootPickerCandidate {
                    actor_id: 3.0,
                    loc_x: 110.0,
                    loc_y: 200.0,
                    eligible: true,
                    combat_allowed: false,
                },
                LootPickerCandidate {
                    actor_id: 2.0,
                    loc_x: 200.0,
                    loc_y: 200.0,
                    eligible: true,
                    combat_allowed: true,
                },
            ],
        );
        assert_eq!(ranked.combat_indices, vec![1]);
        assert_eq!(ranked.all_indices, vec![0, 1]);

        let step = eval_pickup_step(&EvalPickupStepInput {
            can_pickup_loot: true,
            has_active_cleanup_state: false,
            has_picker: true,
            queue_len: 1,
            in_progress: false,
            running: false,
            actor_hits: false,
            actor_casts: false,
            actor_pickin_up: false,
            actor_seated: true,
            pending_support_cast_expires_at: 0.0,
            now: 1000.0,
            party_needs_attention: false,
            invalid_pickup: false,
            any_member_dead: false,
            plan: "following".to_string(),
            actor_id: 2.0,
            pull_phase: "".to_string(),
            puller_id: 0.0,
            item_valid_and_reachable: true,
            in_combat: true,
        });
        assert_eq!(step.action, "start_pickup");
        assert!(step.stand_up);
        assert!(step.set_combat_role);
    }

    #[test]
    fn takeover_join_request_and_prechecks() {
        assert!(takeover_levels_compatible(&[30, 30, 30]));
        assert!(!takeover_levels_compatible(&[10, 60, 60]));
        // The JS ninth-member marginal bonus is 4%, not the C4 payout table's 5%.
        assert!(takeover_levels_compatible(&[34, 60, 60, 60, 60, 60, 60, 60, 60]));
        assert!(!takeover_levels_compatible(&[33, 60, 60, 60, 60, 60, 60, 60, 60]));
        assert!(!takeover_levels_compatible(&[60; 10]));
        assert!(is_join_request("hey guys can I join?"));
        assert!(is_join_request("Could I join your party?"));
        assert!(is_join_request("May I join you guys"));
        assert!(is_join_request("invite me to the team!"));
        assert!(is_join_request("can i party with you"));
        assert!(!is_join_request("can i joiner your guild"));
        assert!(!is_join_request("invite me to guild"));
        assert!(!is_join_request("cant i join?"));

        let err = evaluate_takeover_prechecks(&TakeoverPrecheckInput {
            now: 1000.0,
            player_has_actor: true,
            player_online: true,
            player_dead: false,
            player_existing_companions: 0,
            party_id: Some("p1".to_string()),
            party_status: Some("active".to_string()),
            party_member_ids: vec![1.0, 2.0],
            party_travel: false,
            party_pvp_encounter: false,
            party_has_competition_wait: true,
            party_competition_wait_until: Some(2000.0),
            party_raid_encounter: false,
            party_clan_operation: false,
            objective_source_kind: None,
            objective_has_raid_boss: false,
            objective_kind: None,
            states: vec![
                MemberSpecialOpInput {
                    valid: true,
                    character_id: 1.0,
                    party_id: Some("p1".to_string()),
                    hp: 100.0,
                    travel: false,
                    pvp_encounter: false,
                    has_competition_wait: false,
                    competition_wait_until: None,
                    supply_errand: false,
                    warehouse_workflow: false,
                    craft_shop: false,
                    activity: Some("hunting".to_string()),
                },
                MemberSpecialOpInput {
                    valid: true,
                    character_id: 2.0,
                    party_id: Some("p1".to_string()),
                    hp: 100.0,
                    travel: false,
                    pvp_encounter: false,
                    has_competition_wait: false,
                    competition_wait_until: None,
                    supply_errand: false,
                    warehouse_workflow: false,
                    craft_shop: false,
                    activity: Some("hunting".to_string()),
                },
            ],
        });
        assert_eq!(err.as_deref(), Some("party_busy"));

        assert_eq!(
            validate_restoration_target(
                9001.0,
                &[
                    TakeoverRecordInput {
                        party_id: Some("p1".to_string()),
                        player_id: Some(9001.0)
                    },
                    TakeoverRecordInput {
                        party_id: Some("p1".to_string()),
                        player_id: Some(9001.0)
                    }
                ]
            )
            .as_deref(),
            Some("p1")
        );
    }

    #[test]
    fn preset_normalization_and_audit() {
        let norm = normalize_preset(
            &RawPresetInput {
                valid_root: true,
                version: Some(1.0),
                main: Some(vec![RawPresetMember {
                    id: Some(201.0),
                    name: None,
                }]),
                additional: Some(vec![RawPresetAdditionalGroup {
                    leader_id: Some(301.0),
                    members: Some(vec![
                        RawPresetMember {
                            id: Some(301.0),
                            name: Some("Char301".to_string()),
                        },
                        RawPresetMember {
                            id: Some(302.0),
                            name: Some("Char302".to_string()),
                        },
                    ]),
                }]),
            },
            9001.0,
        )
        .unwrap();
        assert_eq!(norm.main[0].name, "#201");

        let audit = audit_restoration(
            &norm,
            &[201.0],
            &[RestorationGroupInput {
                present: true,
                number: 1,
                owner_id: 302.0,
                member_ids: vec![302.0],
            }],
            &[UnavailablePresetMember {
                id: 301.0,
                name: "Char301".to_string(),
                reason: "invite_refused".to_string(),
            }],
            &[
                (201.0, "Char201".to_string()),
                (301.0, "Char301".to_string()),
                (302.0, "Char302".to_string()),
            ],
        );
        assert!(!audit.complete);
        assert_eq!(audit.additional[0].count, 1);
        assert!(!audit.additional[0].complete);
        assert_eq!(
            audit.messages,
            vec![
                "Main party: 2/2.",
                "Additional party 1: 1/2.",
                "Additional party 1 unavailable: Char301. Use .partyrestore to retry."
            ]
        );
    }
}
