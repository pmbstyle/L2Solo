//! Pure-safe, zero-dependency Rust domain kernels for bot travel, town transit,
//! companion shopping/supply errands, party combat state/loot/archer policies,
//! and hot/mob resource competition.

use std::cmp::Ordering;
use std::collections::HashSet;

pub const SOE_CAST_MS: f64 = 20_000.0;
pub const TELEPORT_SETTLE_MS: f64 = 1_200.0;
pub const GATEKEEPER_INTERACTION_RADIUS: f64 = 300.0;
pub const MOVE_RETRY_MS: f64 = 1_000.0;

pub const TRANSIT_RETRY_MS: f64 = 60_000.0;
pub const TRANSIT_STUCK_MS: f64 = 120_000.0;
pub const TRANSIT_ESCAPE_COOLDOWN_MS: f64 = 600_000.0;

pub const COMPANION_TRANSIT_RETRY_DELAY_MS: f64 = 5_000.0;

pub const TOWN_CENTER_RADIUS: f64 = 1_500.0;
pub const GUIDE_CORE_RADIUS: f64 = 1_500.0;

pub const MAX_SUPPLY_REQUEST_AMOUNT: i32 = 5_000;
pub const MAX_PURCHASES_PER_VISIT: u32 = 12;

pub const COMPETITION_WAIT_MS: f64 = 15_000.0;
pub const COMPETITION_COOLDOWN_MS: f64 = 120_000.0;
pub const MOB_CLAIM_MS: f64 = 15_000.0;
pub const MOB_COOLDOWN_MS: f64 = 120_000.0;

pub const CORPSE_COMBAT_DANGER_DISTANCE: f64 = 1_400.0;
pub const LOOT_ATTACK_MARGIN: f64 = 100.0;
pub const ARCHER_PARTY_RADIUS: f64 = 1_500.0;

#[inline]
pub fn cmp_f64_asc(a: f64, b: f64) -> Ordering {
    if a == b {
        Ordering::Equal
    } else {
        a.total_cmp(&b)
    }
}

#[inline]
pub fn dist2d(ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    (ax - bx).hypot(ay - by)
}

#[inline]
pub fn distance_to_segment_2d(px: f64, py: f64, fx: f64, fy: f64, tx: f64, ty: f64) -> f64 {
    let dx = tx - fx;
    let dy = ty - fy;
    let len_sq = dx * dx + dy * dy;
    if len_sq <= 0.0 || !len_sq.is_finite() {
        return (px - fx).hypot(py - fy);
    }
    let t = (((px - fx) * dx + (py - fy) * dy) / len_sq).clamp(0.0, 1.0);
    (px - (fx + t * dx)).hypot(py - (fy + t * dy))
}

#[inline]
pub fn fmt_js_number(v: f64) -> String {
    if !v.is_finite() {
        return "0".to_string();
    }
    if v.fract() == 0.0 && v.abs() < 9.0e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

// ===========================================================================
// 1. BotSpotTravel
// ===========================================================================

#[derive(Debug, Clone, PartialEq)]
pub struct SpotPoint {
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

pub fn parse_finite_point(x: Option<f64>, y: Option<f64>, z: Option<f64>) -> Option<SpotPoint> {
    let lx = x?;
    let ly = y?;
    let lz = z?;
    if lx.is_finite() && ly.is_finite() && lz.is_finite() {
        Some(SpotPoint {
            loc_x: lx,
            loc_y: ly,
            loc_z: lz,
        })
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpotCancelOut {
    pub ok: bool,
    pub clear_recovery: bool,
}

pub fn spot_cancel_eval(has_reloc: bool, arrival_pending: bool, reason: &str) -> SpotCancelOut {
    if !has_reloc || arrival_pending {
        return SpotCancelOut {
            ok: false,
            clear_recovery: false,
        };
    }
    let clear_recovery = !matches!(
        reason,
        "gatekeeper_route_unreachable" | "gatekeeper_route_timeout"
    );
    SpotCancelOut {
        ok: true,
        clear_recovery,
    }
}

pub fn spot_arrival_summary(
    method: &str,
    bot_name: &str,
    spot_name: &str,
    gatekeeper_town: &str,
    gatekeeper_name: &str,
) -> String {
    let bot = if bot_name.is_empty() { "Bot" } else { bot_name };
    let spot = if spot_name.is_empty() {
        "a hunting ground"
    } else {
        spot_name
    };
    match method {
        "clan_hall" => format!("{bot} teleported from the clan hall to {spot}."),
        "town_gatekeeper" => {
            let town = if gatekeeper_town.is_empty() {
                "town"
            } else {
                gatekeeper_town
            };
            let gk = if gatekeeper_name.is_empty() {
                "the gatekeeper"
            } else {
                gatekeeper_name
            };
            format!("{bot} left {town} through {gk} and reached {spot}.")
        }
        _ => format!("{bot} reached {spot} via SoE and gatekeeper."),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpotScrollCompleteOut {
    pub action: String,
    pub reason: Option<String>,
}

#[allow(clippy::too_many_arguments)]
pub fn spot_eval_scroll_complete(
    dead: bool,
    casts: bool,
    combat_threat: bool,
    party_return_combat: bool,
    has_origin: bool,
    ox: f64,
    oy: f64,
    oz: f64,
    cx: f64,
    cy: f64,
    cz: f64,
    has_transit_town: bool,
) -> SpotScrollCompleteOut {
    if dead {
        return SpotScrollCompleteOut {
            action: "cancel".to_string(),
            reason: Some("death".to_string()),
        };
    }
    if !casts {
        return SpotScrollCompleteOut {
            action: "cancel".to_string(),
            reason: Some("cast_interrupted".to_string()),
        };
    }
    if combat_threat || party_return_combat {
        return SpotScrollCompleteOut {
            action: "cancel".to_string(),
            reason: Some("combat_interrupt".to_string()),
        };
    }
    if has_origin && (dist2d(cx, cy, ox, oy) > 16.0 || (cz - oz).abs() > 32.0) {
        return SpotScrollCompleteOut {
            action: "cancel".to_string(),
            reason: Some("cast_moved".to_string()),
        };
    }
    if has_transit_town {
        SpotScrollCompleteOut {
            action: "transit".to_string(),
            reason: None,
        }
    } else {
        SpotScrollCompleteOut {
            action: "complete".to_string(),
            reason: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpotRecoveryEvalOut {
    pub mode: String,
    pub recovery_key: String,
    pub confirmed: bool,
    pub observe_suspended: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn spot_eval_recovery(
    reloc_active: bool,
    is_gatekeeper: bool,
    arrival_pending: bool,
    approach_ready: bool,
    safe: bool,
    pending_path_request: bool,
    diag_error: bool,
    diag_route_usable: bool,
    diag_at: f64,
    started_at: f64,
    reason: &str,
    town: &str,
    npc_self_id: &str,
) -> SpotRecoveryEvalOut {
    if !reloc_active || !is_gatekeeper || arrival_pending {
        return SpotRecoveryEvalOut {
            mode: "none".to_string(),
            recovery_key: String::new(),
            confirmed: false,
            observe_suspended: false,
        };
    }
    if approach_ready && safe {
        return SpotRecoveryEvalOut {
            mode: "resume".to_string(),
            recovery_key: String::new(),
            confirmed: false,
            observe_suspended: false,
        };
    }
    let recovery_key = format!("{town}:{npc_self_id}");
    let confirmed = !pending_path_request
        && !diag_error
        && (reason == "gatekeeper_route_unreachable"
            || (diag_route_usable
                && !diag_error
                && diag_at >= started_at
                && !pending_path_request));
    SpotRecoveryEvalOut {
        mode: "decide".to_string(),
        recovery_key,
        confirmed,
        observe_suspended: !confirmed,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn spot_eval_tick(
    has_reloc: bool,
    is_gatekeeper: bool,
    arrival_pending: bool,
    dead: bool,
    combat_threat: bool,
    approach_ready: bool,
    interacted: bool,
    now: f64,
    last_command_at: f64,
) -> &'static str {
    if !has_reloc || !is_gatekeeper {
        return "none";
    }
    if arrival_pending {
        return "pending";
    }
    if dead {
        return "cancel_death";
    }
    if combat_threat {
        return "cancel_combat";
    }
    if approach_ready && !interacted {
        return "wait_interact";
    }
    if interacted {
        return "complete";
    }
    if now - last_command_at < MOVE_RETRY_MS {
        return "wait_retry";
    }
    "move"
}

pub fn spot_start_precheck(
    has_reloc: bool,
    reloc_same_spot: bool,
    retry_at: f64,
    now: f64,
    dest_valid: bool,
    has_town: bool,
) -> &'static str {
    if has_reloc {
        return if reloc_same_spot {
            "true"
        } else {
            "false"
        };
    }
    if retry_at > now || !dest_valid {
        return "false";
    }
    if has_town {
        "town"
    } else {
        "scroll"
    }
}

// ===========================================================================
// 2. TownTransitPolicy
// ===========================================================================

#[derive(Debug, Clone, PartialEq)]
pub struct TownSpawnPoint {
    pub name: String,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TownServiceSpawn {
    pub town: String,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

pub fn town_at(
    x: f64,
    y: f64,
    z: f64,
    poly_name: Option<&str>,
    poly_z: f64,
    respawns: &[TownSpawnPoint],
    service_spawns: &[TownServiceSpawn],
) -> Option<String> {
    if !x.is_finite() || !y.is_finite() || !z.is_finite() {
        return None;
    }
    if let Some(name) = poly_name {
        if !name.is_empty() && (z - poly_z).abs() <= 512.0 {
            return Some(name.to_string());
        }
    }
    for t in respawns {
        if dist2d(x, y, t.loc_x, t.loc_y) <= 1_500.0 && (z - t.loc_z).abs() <= 256.0 {
            return Some(t.name.clone());
        }
    }
    for s in service_spawns {
        if dist2d(x, y, s.loc_x, s.loc_y) <= 512.0 && (z - s.loc_z).abs() <= 128.0 {
            return Some(s.town.clone());
        }
    }
    None
}

pub fn defer_retry_at(now: f64, bot_id: f64) -> f64 {
    let jitter = if bot_id.is_finite() {
        ((bot_id as i64) % 5_000).abs() as f64
    } else {
        0.0
    };
    now + TRANSIT_RETRY_MS + jitter
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecoveryStateIn {
    pub has_state: bool,
    pub state_key: String,
    pub seen_at: f64,
    pub anchor_x: f64,
    pub anchor_y: f64,
    pub anchor_z: f64,
    pub stalled_at: f64,
    pub failures: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecoveryStateOut {
    pub reset: bool,
    pub key: String,
    pub anchor_x: f64,
    pub anchor_y: f64,
    pub anchor_z: f64,
    pub stalled_at: f64,
    pub seen_at: f64,
    pub failures: u32,
    pub update_attempt: bool,
}

pub fn observe_recovery(
    cur: &RecoveryStateIn,
    px: f64,
    py: f64,
    pz: f64,
    key: &str,
    suspended: bool,
    now: f64,
) -> RecoveryStateOut {
    let should_reset = !cur.has_state
        || cur.state_key != key
        || now - cur.seen_at > TRANSIT_ESCAPE_COOLDOWN_MS
        || dist2d(px, py, cur.anchor_x, cur.anchor_y) >= 96.0
        || (pz - cur.anchor_z).abs() >= 64.0
        || suspended;
    if should_reset {
        RecoveryStateOut {
            reset: true,
            key: key.to_string(),
            anchor_x: px,
            anchor_y: py,
            anchor_z: pz,
            stalled_at: now,
            seen_at: now,
            failures: 0,
            update_attempt: false,
        }
    } else {
        RecoveryStateOut {
            reset: false,
            key: cur.state_key.clone(),
            anchor_x: cur.anchor_x,
            anchor_y: cur.anchor_y,
            anchor_z: cur.anchor_z,
            stalled_at: cur.stalled_at,
            seen_at: now,
            failures: cur.failures,
            update_attempt: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct EscapeEvalOut {
    pub state: RecoveryStateOut,
    pub escape: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn escape_after_failure(
    cur: &RecoveryStateIn,
    px: f64,
    py: f64,
    pz: f64,
    key: &str,
    attempt_matches: bool,
    now: f64,
    last_emergency_at: Option<f64>,
) -> EscapeEvalOut {
    let mut state = observe_recovery(cur, px, py, pz, key, false, now);
    if state.reset || !attempt_matches {
        state.update_attempt = true;
        state.failures = state.failures.saturating_add(1);
    }
    let cooldown_ok = match last_emergency_at {
        None => true,
        Some(t) if t == 0.0 || t.is_nan() => true,
        Some(t) => now - t >= TRANSIT_ESCAPE_COOLDOWN_MS,
    };
    let escape =
        state.failures >= 3 && now - state.stalled_at >= TRANSIT_STUCK_MS && cooldown_ok;
    EscapeEvalOut { state, escape }
}

pub fn route_town(
    origin_town: Option<&str>,
    from_x: f64,
    from_y: f64,
    to_town: Option<&str>,
    to_x: f64,
    to_y: f64,
    known_town_names: &[String],
) -> Option<String> {
    if let Some(origin) = origin_town {
        if !origin.is_empty() {
            return Some(origin.to_string());
        }
    }
    let dest_town = to_town?;
    if known_town_names.iter().any(|n| n == dest_town)
        && dist2d(from_x, from_y, to_x, to_y) <= 7_500.0
    {
        Some(dest_town.to_string())
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct InteractStepOut {
    pub clear: bool,
    pub set_ready_at: Option<f64>,
    pub result: bool,
}

pub fn interact_step(
    ready: bool,
    existing_ready_at: Option<f64>,
    bot_id: f64,
    now: f64,
) -> InteractStepOut {
    if !ready {
        return InteractStepOut {
            clear: true,
            set_ready_at: None,
            result: false,
        };
    }
    let ready_at = existing_ready_at.unwrap_or(0.0);
    if ready_at == 0.0 || ready_at.is_nan() {
        let id = if bot_id.is_finite() {
            (bot_id as i64).unsigned_abs() as u32
        } else {
            0
        };
        let hash_offset = (id.wrapping_mul(2_654_435_761) % 900) as f64;
        return InteractStepOut {
            clear: false,
            set_ready_at: Some(now + 700.0 + hash_offset),
            result: false,
        };
    }
    InteractStepOut {
        clear: false,
        set_ready_at: None,
        result: now >= ready_at,
    }
}

// ===========================================================================
// 3. CompanionTownTransit
// ===========================================================================

#[derive(Debug, Clone, PartialEq)]
pub struct CompTransitTickOut {
    pub action: String,
    pub handled: bool,
    pub completed: bool,
    pub status: String,
    pub retry_at: Option<f64>,
}

#[allow(clippy::too_many_arguments)]
pub fn comp_transit_eval_tick(
    now: f64,
    has_transit: bool,
    transit_source: &str,
    transit_target: &str,
    transit_retry_at: f64,
    has_current: bool,
    cur_source: &str,
    cur_target: &str,
    approach_ready: bool,
    interacted: bool,
    nav_status: Option<&str>,
) -> CompTransitTickOut {
    if !has_transit && !has_current {
        return CompTransitTickOut {
            action: "none".to_string(),
            handled: false,
            completed: false,
            status: String::new(),
            retry_at: None,
        };
    }
    if has_transit && !has_current {
        return CompTransitTickOut {
            action: "clear".to_string(),
            handled: false,
            completed: true,
            status: String::new(),
            retry_at: None,
        };
    }
    let needs_restart = !has_transit
        || (cur_source != transit_source || cur_target != transit_target);
    if needs_restart && nav_status.is_none() {
        return CompTransitTickOut {
            action: if has_transit { "restart" } else { "start" }.to_string(),
            handled: true,
            completed: false,
            status: String::new(),
            retry_at: None,
        };
    }
    if transit_retry_at > now {
        return CompTransitTickOut {
            action: "waiting".to_string(),
            handled: true,
            completed: false,
            status: "waiting".to_string(),
            retry_at: None,
        };
    }
    if approach_ready && !interacted {
        return CompTransitTickOut {
            action: "interacting".to_string(),
            handled: true,
            completed: false,
            status: "interacting".to_string(),
            retry_at: None,
        };
    }
    if interacted {
        return CompTransitTickOut {
            action: "teleport".to_string(),
            handled: true,
            completed: true,
            status: "teleported".to_string(),
            retry_at: None,
        };
    }
    if let Some(status) = nav_status {
        let exhausted = status == "exhausted";
        return CompTransitTickOut {
            action: if exhausted { "exhausted" } else { "moved" }.to_string(),
            handled: true,
            completed: false,
            status: status.to_string(),
            retry_at: if exhausted {
                Some(now + COMPANION_TRANSIT_RETRY_DELAY_MS)
            } else {
                None
            },
        };
    }
    CompTransitTickOut {
        action: "approach".to_string(),
        handled: true,
        completed: false,
        status: String::new(),
        retry_at: None,
    }
}

// ===========================================================================
// 4. HotTownRebuff
// ===========================================================================

#[derive(Debug, Clone, PartialEq)]
pub struct RebuffVisitOut {
    pub valid: bool,
    pub key: String,
    pub town: Option<String>,
}

#[allow(clippy::too_many_arguments)]
pub fn rebuff_eval_visit(
    eligible: bool,
    bx: f64,
    by: f64,
    has_guide: bool,
    guide_id: f64,
    guide_name: &str,
    guide_x: f64,
    guide_y: f64,
    guide_in_reach: bool,
    inside_poly: bool,
    has_town: bool,
    town_name: &str,
    town_x: f64,
    town_y: f64,
) -> RebuffVisitOut {
    if !eligible || !has_guide || !guide_in_reach {
        return RebuffVisitOut {
            valid: false,
            key: String::new(),
            town: None,
        };
    }
    let inside_town = inside_poly
        || (has_town && dist2d(bx, by, town_x, town_y) <= TOWN_CENTER_RADIUS)
        || dist2d(bx, by, guide_x, guide_y) <= GUIDE_CORE_RADIUS;
    if !inside_town {
        return RebuffVisitOut {
            valid: false,
            key: String::new(),
            town: None,
        };
    }
    let resolved_town = if !town_name.is_empty() {
        Some(town_name.to_string())
    } else if !guide_name.is_empty() {
        Some(guide_name.to_string())
    } else {
        None
    };
    let key_suffix = resolved_town.as_deref().unwrap_or("town");
    let id_str = fmt_js_number(if guide_id.is_finite() { guide_id } else { 0.0 });
    RebuffVisitOut {
        valid: true,
        key: format!("newbie-guide:{id_str}:{key_suffix}"),
        town: resolved_town,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn rebuff_can_raise_buff_ended(
    same_actor: bool,
    follow_player: bool,
    party_companion: bool,
    has_bg_party: bool,
    buffed: bool,
    in_bag: bool,
    raised: bool,
) -> bool {
    same_actor
        && !follow_player
        && !party_companion
        && !has_bg_party
        && !buffed
        && !in_bag
        && !raised
}

// ===========================================================================
// 5. PartyCombatState
// ===========================================================================

#[allow(clippy::too_many_arguments)]
pub fn party_combat_fighting_corpse(
    hostile_ok: bool,
    combats: bool,
    state_attack: bool,
    dest_id: f64,
    corpse_id: f64,
    nx: f64,
    ny: f64,
    cx: f64,
    cy: f64,
    height_ok: bool,
) -> bool {
    hostile_ok
        && combats
        && state_attack
        && dest_id == corpse_id
        && corpse_id > 0.0
        && dist2d(nx, ny, cx, cy) <= CORPSE_COMBAT_DANGER_DISTANCE
        && height_ok
}

#[derive(Debug, Clone, PartialEq)]
pub struct PartyCombatActionIn {
    pub member_idx: u32,
    pub member_actor_id: f64,
    pub target_id: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PartyCombatEvalIn {
    pub pull_active: bool,
    pub puller_id: f64,
    pub pull_target_id: f64,
    pub ignore_travelling_puller: bool,
    pub ignore_leader_selection: bool,
    pub separated: bool,
    pub ignore_target_ids: Vec<f64>,
    pub has_threat: bool,
    pub threat_actor_id: f64,
    pub threat_target_id: f64,
    pub leader_target_id: f64,
    pub living_actions: Vec<PartyCombatActionIn>,
    pub corpse_attacker_id: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PartyCombatEvalOut {
    pub active: bool,
    pub reason: Option<String>,
    pub source: String,
    pub member_idx: u32,
}

pub fn party_combat_eval(input: &PartyCombatEvalIn) -> PartyCombatEvalOut {
    let is_ignored = |id: f64| -> bool {
        id > 0.0 && input.ignore_target_ids.iter().any(|&x| x == id)
    };
    if input.has_threat && !is_ignored(input.threat_actor_id) {
        let is_travelling_pull_target = input.pull_active
            && input.ignore_travelling_puller
            && input.threat_actor_id == input.pull_target_id
            && input.threat_target_id == input.puller_id;
        if !is_travelling_pull_target {
            return PartyCombatEvalOut {
                active: true,
                reason: Some("threat_targeting_party".to_string()),
                source: "threat".to_string(),
                member_idx: 0,
            };
        }
    }
    if !input.ignore_leader_selection
        && !input.separated
        && input.leader_target_id > 0.0
        && !is_ignored(input.leader_target_id)
    {
        return PartyCombatEvalOut {
            active: true,
            reason: Some("leader_targeting_hostile".to_string()),
            source: "leader".to_string(),
            member_idx: 0,
        };
    }
    for action in &input.living_actions {
        if input.ignore_travelling_puller
            && input.pull_active
            && action.member_actor_id == input.puller_id
        {
            continue;
        }
        if action.target_id > 0.0 && !is_ignored(action.target_id) {
            return PartyCombatEvalOut {
                active: true,
                reason: Some("member_action_against_hostile".to_string()),
                source: "member".to_string(),
                member_idx: action.member_idx,
            };
        }
    }
    if let Some(corpse_npc_id) = input.corpse_attacker_id {
        if !is_ignored(corpse_npc_id) {
            return PartyCombatEvalOut {
                active: true,
                reason: Some("hostile_combat_record".to_string()),
                source: "corpse".to_string(),
                member_idx: 0,
            };
        }
    }
    PartyCombatEvalOut {
        active: false,
        reason: None,
        source: "none".to_string(),
        member_idx: 0,
    }
}

// ===========================================================================
// 6. BotSupplyErrand
// ===========================================================================

#[inline]
pub fn supply_owns_companion(hidden: bool, phase: &str) -> bool {
    hidden && matches!(phase, "cold" | "shopping")
}

#[inline]
pub fn supply_is_board_source(source_type: &str) -> bool {
    matches!(source_type, "afk_player_store" | "afk_bot_store")
}

#[derive(Debug, Clone, PartialEq)]
pub struct SupplyReqValidationOut {
    pub ok: bool,
    pub reason: Option<String>,
    pub amount: i32,
}

pub fn supply_validate_req(
    has_bot: bool,
    has_player: bool,
    is_companion: bool,
    follow_matches: bool,
    has_template: bool,
    amount_raw: f64,
    has_active: bool,
) -> SupplyReqValidationOut {
    if !has_bot || !has_player || !is_companion || !follow_matches {
        return SupplyReqValidationOut {
            ok: false,
            reason: Some("not_a_party_companion".to_string()),
            amount: 0,
        };
    }
    if !has_template {
        return SupplyReqValidationOut {
            ok: false,
            reason: Some("unsupported_supply_item".to_string()),
            amount: 0,
        };
    }
    let floored = if amount_raw.is_finite() {
        amount_raw.floor()
    } else {
        0.0
    };
    if !(1.0..=(MAX_SUPPLY_REQUEST_AMOUNT as f64)).contains(&floored) {
        return SupplyReqValidationOut {
            ok: false,
            reason: Some("invalid_supply_amount".to_string()),
            amount: 0,
        };
    }
    if has_active {
        return SupplyReqValidationOut {
            ok: false,
            reason: Some("supply_errand_active".to_string()),
            amount: 0,
        };
    }
    SupplyReqValidationOut {
        ok: true,
        reason: None,
        amount: floored as i32,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SupplyOfferValidationOut {
    pub ok: bool,
    pub reason: Option<String>,
    pub cost: f64,
}

pub fn supply_validate_offer(
    has_offer: bool,
    stackable: bool,
    amount: i32,
    unit_price: f64,
    money: f64,
) -> SupplyOfferValidationOut {
    if !has_offer {
        return SupplyOfferValidationOut {
            ok: false,
            reason: Some("supply_not_available".to_string()),
            cost: 0.0,
        };
    }
    if !stackable && amount != 1 {
        return SupplyOfferValidationOut {
            ok: false,
            reason: Some("non_stackable_supply_amount".to_string()),
            cost: 0.0,
        };
    }
    let cost = unit_price * (amount as f64);
    if !cost.is_finite() || cost <= 0.0 {
        return SupplyOfferValidationOut {
            ok: false,
            reason: Some("supply_price_invalid".to_string()),
            cost: 0.0,
        };
    }
    if money < cost {
        return SupplyOfferValidationOut {
            ok: false,
            reason: Some("not_enough_adena".to_string()),
            cost,
        };
    }
    SupplyOfferValidationOut {
        ok: true,
        reason: None,
        cost,
    }
}

pub fn supply_resolve_town(
    offer_town: &str,
    offer_x: Option<f64>,
    offer_y: Option<f64>,
    offer_z: Option<f64>,
    pathfinder_towns: &[TownSpawnPoint],
    respawn_towns: &[TownSpawnPoint],
) -> Option<TownSpawnPoint> {
    if let Some(pt) = parse_finite_point(offer_x, offer_y, offer_z) {
        return Some(TownSpawnPoint {
            name: offer_town.to_string(),
            loc_x: pt.loc_x,
            loc_y: pt.loc_y,
            loc_z: pt.loc_z,
        });
    }
    if let Some(t) = pathfinder_towns.iter().find(|c| c.name == offer_town) {
        return Some(t.clone());
    }
    respawn_towns.iter().find(|c| c.name == offer_town).cloned()
}

#[derive(Debug, Clone, PartialEq)]
pub struct SupplyReceiptOut {
    pub ok: bool,
    pub pending: bool,
    pub reason: Option<String>,
}

pub fn supply_eval_receipt(
    has_receipt: bool,
    pending: bool,
    outcome: &str,
    has_item: bool,
) -> SupplyReceiptOut {
    if !has_receipt {
        return SupplyReceiptOut {
            ok: false,
            pending: false,
            reason: Some("supply_meeting_receipt_missing".to_string()),
        };
    }
    if pending {
        return SupplyReceiptOut {
            ok: true,
            pending: true,
            reason: None,
        };
    }
    if outcome != "completed" {
        return SupplyReceiptOut {
            ok: false,
            pending: false,
            reason: Some("supply_meeting_cancelled".to_string()),
        };
    }
    if !has_item {
        return SupplyReceiptOut {
            ok: false,
            pending: false,
            reason: Some("purchase_inventory_sync_failed".to_string()),
        };
    }
    SupplyReceiptOut {
        ok: true,
        pending: false,
        reason: None,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn supply_match_board_offer(
    offer_rec: f64,
    offer_line: f64,
    offer_count: f64,
    offer_price: f64,
    err_rec: f64,
    err_line: f64,
    err_amount: f64,
    err_price: f64,
) -> bool {
    offer_rec == err_rec
        && offer_line == err_line
        && offer_count >= err_amount
        && offer_price == err_price
}

#[derive(Debug, Clone, PartialEq)]
pub struct SupplyStepOut {
    pub ok: bool,
    pub is_board: bool,
    pub reason: Option<String>,
    pub telemetry_status: String,
}

pub fn supply_eval_purchase_step(
    bot_can_buy: bool,
    source_type: &str,
    board_offer_found: bool,
    fixed_line_found: bool,
    fixed_line_price: f64,
    unit_price: f64,
    authored_found: bool,
) -> SupplyStepOut {
    let fail = |reason: &str, status: &str| SupplyStepOut {
        ok: false,
        is_board: false,
        reason: Some(reason.to_string()),
        telemetry_status: status.to_string(),
    };
    if !bot_can_buy {
        return fail("configured_supply_retired", "");
    }
    let is_board = supply_is_board_source(source_type);
    if !is_board && !matches!(source_type, "npc" | "configured_store") {
        return fail("supply_source_unavailable", "");
    }
    if is_board && !board_offer_found {
        return fail("supply_source_changed", "");
    }
    if source_type == "configured_store" {
        if !fixed_line_found {
            return fail("configured_store_unavailable", "failed");
        }
        if fixed_line_price != unit_price {
            return fail("configured_store_price_changed", "rejected");
        }
        if !authored_found {
            return fail("configured_store_unavailable", "");
        }
    }
    SupplyStepOut {
        ok: true,
        is_board,
        reason: None,
        telemetry_status: String::new(),
    }
}

pub fn supply_eval_purchase_outcome(
    qty: f64,
    req_amount: f64,
    has_item: bool,
) -> SupplyStepOut {
    if qty != req_amount {
        return SupplyStepOut {
            ok: false,
            is_board: false,
            reason: Some("purchase_quantity_mismatch".to_string()),
            telemetry_status: "failed".to_string(),
        };
    }
    if !has_item {
        return SupplyStepOut {
            ok: false,
            is_board: false,
            reason: Some("purchase_inventory_sync_failed".to_string()),
            telemetry_status: "failed".to_string(),
        };
    }
    SupplyStepOut {
        ok: true,
        is_board: false,
        reason: None,
        telemetry_status: "completed".to_string(),
    }
}

pub fn supply_classify_error(message: &str) -> String {
    if message.to_ascii_lowercase().contains("not enough adena") {
        "not_enough_adena".to_string()
    } else if message.is_empty() {
        "purchase_failed".to_string()
    } else {
        message.to_string()
    }
}

// ===========================================================================
// 7. CompanionEquipmentShopping
// ===========================================================================

#[derive(Debug, Clone, PartialEq)]
pub struct ShopAutoLeafOut {
    pub mode: String,
    pub self_id: f64,
    pub amount: f64,
    pub bridge: bool,
    pub has_ratio: bool,
    pub budget: f64,
}

#[allow(clippy::too_many_arguments)]
pub fn shop_eval_auto_leaf(
    decided: bool,
    activity: &str,
    item_id: f64,
    leaf_town: Option<&str>,
    town_name: &str,
    slot: f64,
    excluded_slots: &[f64],
    remaining: f64,
    ratio: f64,
    weapon_bridge: bool,
    has_weapon: bool,
    leaf_unit_price: f64,
    worth: Option<f64>,
    payable_money: f64,
) -> ShopAutoLeafOut {
    let empty = |mode: &str| ShopAutoLeafOut {
        mode: mode.to_string(),
        self_id: 0.0,
        amount: 0.0,
        bridge: false,
        has_ratio: false,
        budget: 0.0,
    };
    if !decided {
        return empty("pending");
    }
    if activity != "shopping" || item_id == 0.0 || !item_id.is_finite() {
        return empty("none");
    }
    if let Some(lt) = leaf_town {
        if !lt.is_empty() && lt != town_name {
            return empty("none");
        }
    }
    if slot > 0.0 && excluded_slots.contains(&slot) {
        return empty("none");
    }
    if !(remaining > 0.0) {
        return empty("none");
    }
    let bridge = weapon_bridge && !has_weapon;
    let cap = if bridge {
        if leaf_unit_price > 0.0 {
            leaf_unit_price
        } else {
            f64::INFINITY
        }
    } else {
        worth.unwrap_or(f64::INFINITY)
    };
    let budget = (payable_money / remaining).min(cap);
    ShopAutoLeafOut {
        mode: "search".to_string(),
        self_id: item_id,
        amount: remaining,
        bridge,
        has_ratio: ratio > 0.0,
        budget,
    }
}

pub fn shop_accept_hot_offer(
    row_count: f64,
    amount: f64,
    row_source_type: &str,
    is_live_player_store: bool,
    leaf_source_type: Option<&str>,
) -> bool {
    if row_count < amount {
        return false;
    }
    if row_source_type == "private_store" && is_live_player_store {
        return true;
    }
    match leaf_source_type {
        None | Some("") => true,
        Some("npc") => row_source_type == "npc",
        Some(_) => supply_is_board_source(row_source_type),
    }
}

pub fn shop_can_reuse_prev(
    strategy: &str,
    self_id: f64,
    slot: f64,
    excluded_slots: &[f64],
    owned_amount: f64,
    pending_amount: f64,
    has_offers: bool,
) -> bool {
    strategy == "market"
        && self_id > 0.0
        && !excluded_slots.contains(&slot)
        && owned_amount < pending_amount
        && has_offers
}

#[derive(Debug, Clone, PartialEq)]
pub struct AltNpcCandidate {
    pub source_id: f64,
    pub available: bool,
    pub price: f64,
    pub loc_x: f64,
    pub loc_y: f64,
}

pub fn shop_pick_alt_npc(
    bot_x: f64,
    bot_y: f64,
    budget: f64,
    failed_ids: &[f64],
    candidates: &[AltNpcCandidate],
) -> Option<u32> {
    let mut best: Option<(usize, f64, f64)> = None;
    for (idx, c) in candidates.iter().enumerate() {
        if !c.available
            || !(c.price > 0.0)
            || c.price > budget
            || failed_ids.contains(&c.source_id)
        {
            continue;
        }
        let d = dist2d(c.loc_x, c.loc_y, bot_x, bot_y);
        match best {
            None => best = Some((idx, c.price, d)),
            Some((_, bp, bd)) => {
                let ord = cmp_f64_asc(c.price, bp).then_with(|| cmp_f64_asc(d, bd));
                if ord == Ordering::Less {
                    best = Some((idx, c.price, d));
                }
            }
        }
    }
    best.map(|(idx, _, _)| idx as u32)
}

// ===========================================================================
// 8. HotResourceCompetition
// ===========================================================================

#[derive(Debug, Clone, PartialEq)]
pub struct CompSideOut {
    pub valid: bool,
    pub owner_idx: u32,
    pub signature: String,
}

#[allow(clippy::too_many_arguments)]
pub fn comp_validate_side(
    autonomous: bool,
    has_bg_party_id: bool,
    party_id: Option<&str>,
    party_status: &str,
    party_member_count: u32,
    party_leader_id: f64,
    party_updated_at: f64,
    has_cold_party: bool,
    member_ids: &[f64],
) -> CompSideOut {
    let invalid = || CompSideOut {
        valid: false,
        owner_idx: 0,
        signature: String::new(),
    };
    if !autonomous || member_ids.len() > 9 {
        return invalid();
    }
    let mut uniq = HashSet::with_capacity(member_ids.len());
    for &id in member_ids {
        let key = id as i64;
        if !uniq.insert(key) {
            return invalid();
        }
    }
    let owner_idx = if has_bg_party_id {
        if party_status != "hot"
            || member_ids.len() != party_member_count as usize
            || member_ids.len() < 2
        {
            return invalid();
        }
        match member_ids.iter().position(|&id| id == party_leader_id) {
            Some(idx) => idx as u32,
            None => return invalid(),
        }
    } else {
        if has_cold_party {
            return invalid();
        }
        0
    };
    let mut sorted = member_ids.to_vec();
    sorted.sort_by(|a, b| cmp_f64_asc(*a, *b));
    let ids_part: Vec<String> = sorted.into_iter().map(fmt_js_number).collect();
    let pid = party_id.unwrap_or("null");
    let signature = format!(
        "{pid}|{}|{}",
        fmt_js_number(party_updated_at),
        ids_part.join(",")
    );
    CompSideOut {
        valid: true,
        owner_idx,
        signature,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn comp_eval_available(
    autonomous: bool,
    ai_active: bool,
    staging: bool,
    hunting: bool,
    alive: bool,
    hp_pos: bool,
    no_busy_flags: bool,
    no_threats: bool,
    not_arena: bool,
    can_basic: bool,
) -> bool {
    autonomous
        && ai_active
        && !staging
        && hunting
        && alive
        && hp_pos
        && no_busy_flags
        && no_threats
        && not_arena
        && can_basic
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompTickOut {
    pub action: String,
    pub result: bool,
    pub next_move_at: f64,
}

#[allow(clippy::too_many_arguments)]
pub fn comp_eval_tick(
    now: f64,
    has_cmd: bool,
    has_commit: bool,
    incoming_self: bool,
    cmd_until: f64,
    sig_matches: bool,
    incoming_unit: bool,
    all_available: bool,
    has_dest: bool,
    casts: bool,
    hits: bool,
    pending_path: bool,
    towards: bool,
    dist_to: f64,
    next_move_at: f64,
) -> CompTickOut {
    if !has_cmd {
        return CompTickOut {
            action: "none".to_string(),
            result: has_commit && !incoming_self,
            next_move_at: 0.0,
        };
    }
    if now >= cmd_until || !sig_matches || incoming_unit || !all_available {
        return CompTickOut {
            action: "clear".to_string(),
            result: false,
            next_move_at: 0.0,
        };
    }
    if has_dest
        && !casts
        && !hits
        && !pending_path
        && !towards
        && dist_to > 80.0
        && now >= next_move_at
    {
        return CompTickOut {
            action: "move".to_string(),
            result: true,
            next_move_at: now + 1_500.0,
        };
    }
    CompTickOut {
        action: "hold".to_string(),
        result: true,
        next_move_at: 0.0,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn comp_blocked_target(
    autonomous: bool,
    decision_matches: bool,
    decision_action: &str,
    decision_until: f64,
    claimant_matches: bool,
    has_avoid: bool,
    avoid_until: f64,
    mob_x: f64,
    mob_y: f64,
    mob_z: f64,
    avoid_x: f64,
    avoid_y: f64,
    avoid_z: f64,
    now: f64,
) -> (bool, bool) {
    if !autonomous {
        return (false, false);
    }
    if decision_matches && decision_action != "contest" && now < decision_until && claimant_matches {
        return (true, false);
    }
    let clear_avoid = has_avoid && now >= avoid_until;
    let blocked = has_avoid
        && now < avoid_until
        && dist2d(mob_x, mob_y, avoid_x, avoid_y) < 1_000.0
        && (mob_z - avoid_z).abs() < 500.0;
    (blocked, clear_avoid)
}

pub fn comp_resolve_action(
    outcome_action: &str,
    avoid_plans_ok: bool,
) -> (&'static str, bool, bool) {
    let executed = if avoid_plans_ok && outcome_action == "avoid" {
        "avoid"
    } else if outcome_action == "coexist" {
        "coexist"
    } else {
        "yield"
    };
    (executed, executed == "yield", executed == "avoid")
}

// ===========================================================================
// 9. PartyCombatLootPolicy
// ===========================================================================

#[allow(clippy::too_many_arguments)]
pub fn loot_hazard_clearance(
    state_attack: bool,
    is_raid: bool,
    has_tank: bool,
    tank_alive: bool,
    tank_x: f64,
    tank_y: f64,
    npc_x: f64,
    npc_y: f64,
    tank_range: Option<f64>,
    attack_range: Option<f64>,
    skill_reaches: &[f64],
    fallback: f64,
) -> f64 {
    if !state_attack || is_raid || !has_tank || !tank_alive {
        return fallback;
    }
    let (Some(tr), Some(ar)) = (tank_range, attack_range) else {
        return fallback;
    };
    if !tr.is_finite() || !ar.is_finite() || dist2d(npc_x, npc_y, tank_x, tank_y) > tr + LOOT_ATTACK_MARGIN {
        return fallback;
    }
    let mut reach = ar.max(50.0);
    for &sr in skill_reaches {
        if !sr.is_finite() {
            return fallback;
        }
        reach = reach.max(sr);
    }
    (reach + LOOT_ATTACK_MARGIN).max(150.0)
}

#[derive(Debug, Clone, PartialEq)]
pub struct LootNpcIn {
    pub x: f64,
    pub y: f64,
    pub clearance: f64,
}

#[allow(clippy::too_many_arguments)]
pub fn loot_check_geometry(
    from_x: f64,
    from_y: f64,
    from_z: f64,
    to_x: f64,
    to_y: f64,
    to_z: f64,
    anchor_x: f64,
    anchor_y: f64,
    bot_stay: bool,
    npcs: &[LootNpcIn],
) -> bool {
    let d_from_to = dist2d(from_x, from_y, to_x, to_y);
    if d_from_to > 500.0
        || dist2d(to_x, to_y, anchor_x, anchor_y) > 600.0
        || dist2d(from_x, from_y, anchor_x, anchor_y) > 600.0
        || (from_z - to_z).abs() > 64.0
        || (bot_stay && d_from_to > 50.0)
    {
        return false;
    }
    for npc in npcs {
        if distance_to_segment_2d(npc.x, npc.y, from_x, from_y, to_x, to_y) <= npc.clearance {
            return false;
        }
    }
    true
}

// ===========================================================================
// 10. BotMobCompetition
// ===========================================================================

pub fn mob_comp_sanitize_name(raw: &str) -> String {
    let base = if raw.is_empty() { "You" } else { raw };
    base.chars()
        .filter(|&c| (c as u32) >= 0x20)
        .take(24)
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct MobCompEvalOut {
    pub status: String,
    pub need_memory_event: bool,
    pub consider_revenge: bool,
    pub assertive: bool,
    pub clean_name: String,
}

#[allow(clippy::too_many_arguments)]
pub fn mob_comp_eval_step(
    mob_valid: bool,
    attacker_valid: bool,
    has_claim: bool,
    claim_valid: bool,
    same_owner: bool,
    owner_bot_eligible: bool,
    memory_done: bool,
    considered: bool,
    revenge_eligible: bool,
    cooldown_ready: bool,
    assertiveness: f64,
    rival_name: &str,
) -> MobCompEvalOut {
    let stop = |status: &str| MobCompEvalOut {
        status: status.to_string(),
        need_memory_event: false,
        consider_revenge: false,
        assertive: false,
        clean_name: String::new(),
    };
    if !mob_valid || !attacker_valid {
        return stop("ignore");
    }
    if !has_claim || !claim_valid {
        return stop("new_claim");
    }
    if same_owner {
        return stop("refresh");
    }
    let need_memory_event = !memory_done && owner_bot_eligible;
    if considered || !owner_bot_eligible || !revenge_eligible {
        return MobCompEvalOut {
            status: "contested".to_string(),
            need_memory_event,
            consider_revenge: false,
            assertive: false,
            clean_name: String::new(),
        };
    }
    if !cooldown_ready {
        return MobCompEvalOut {
            status: "cooldown".to_string(),
            need_memory_event,
            consider_revenge: false,
            assertive: false,
            clean_name: String::new(),
        };
    }
    MobCompEvalOut {
        status: "revenge".to_string(),
        need_memory_event,
        consider_revenge: true,
        assertive: assertiveness > 0.6,
        clean_name: mob_comp_sanitize_name(rival_name),
    }
}

// ===========================================================================
// 11. PartyArcherCombatPolicy
// ===========================================================================

#[derive(Debug, Clone, PartialEq)]
pub struct ArcherThreatNpcIn {
    pub npc_id: f64,
    pub victim_vulnerable: bool,
    pub dist_to_victim: f64,
}

pub fn archer_conserve_skills_eval(
    pvp: bool,
    role: &str,
    has_leader: bool,
    any_member_low_hp: bool,
    threats: &[ArcherThreatNpcIn],
) -> bool {
    if pvp || role != "archer" || !has_leader || any_member_low_hp {
        return false;
    }
    let mut seen_ids = HashSet::new();
    for t in threats {
        if t.dist_to_victim > ARCHER_PARTY_RADIUS {
            continue;
        }
        if t.victim_vulnerable {
            return false;
        }
        seen_ids.insert(t.npc_id as i64);
        if seen_ids.len() >= 2 {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_spot_travel_scroll_and_recovery() {
        let cancel = spot_cancel_eval(true, false, "gatekeeper_route_timeout");
        assert!(cancel.ok && !cancel.clear_recovery);
        let cancel2 = spot_cancel_eval(true, false, "pvp_defense");
        assert!(cancel2.ok && cancel2.clear_recovery);

        assert_eq!(
            spot_arrival_summary("clan_hall", "Alice", "Cruma", "", ""),
            "Alice teleported from the clan hall to Cruma."
        );
        assert_eq!(
            spot_arrival_summary("town_gatekeeper", "Bob", "DVC", "Giran", "Clarissa"),
            "Bob left Giran through Clarissa and reached DVC."
        );

        let moved = spot_eval_scroll_complete(
            false, true, false, false, true, 0.0, 0.0, 0.0, 20.0, 0.0, 0.0, false,
        );
        assert_eq!(moved.action, "cancel");
        assert_eq!(moved.reason.as_deref(), Some("cast_moved"));

        let rec = spot_eval_recovery(
            true,
            true,
            false,
            false,
            true,
            false,
            false,
            true,
            100.0,
            50.0,
            "gatekeeper_route_timeout",
            "Giran",
            "7080",
        );
        assert_eq!(rec.mode, "decide");
        assert_eq!(rec.recovery_key, "Giran:7080");
        assert!(rec.confirmed);
        assert!(!rec.observe_suspended);
    }

    #[test]
    fn test_town_transit_recovery_and_escape() {
        let empty = RecoveryStateIn {
            has_state: false,
            state_key: String::new(),
            seen_at: 0.0,
            anchor_x: 0.0,
            anchor_y: 0.0,
            anchor_z: 0.0,
            stalled_at: 0.0,
            failures: 0,
        };
        let s1 = observe_recovery(&empty, 0.0, 0.0, 0.0, "gate", false, 1000.0);
        assert!(s1.reset);
        assert_eq!(s1.failures, 0);

        let cur = |s: &RecoveryStateOut| RecoveryStateIn {
            has_state: true,
            state_key: s.key.clone(),
            seen_at: s.seen_at,
            anchor_x: s.anchor_x,
            anchor_y: s.anchor_y,
            anchor_z: s.anchor_z,
            stalled_at: s.stalled_at,
            failures: s.failures,
        };

        let e1 = escape_after_failure(&cur(&s1), 0.0, 0.0, 0.0, "gate", false, 1000.0, None);
        assert!(!e1.escape && e1.state.update_attempt);
        assert_eq!(e1.state.failures, 1);

        let e1_dup =
            escape_after_failure(&cur(&e1.state), 0.0, 0.0, 0.0, "gate", true, 61000.0, None);
        assert_eq!(e1_dup.state.failures, 1);
        assert!(!e1_dup.state.update_attempt);

        let e2 =
            escape_after_failure(&cur(&e1_dup.state), 0.0, 0.0, 0.0, "gate", false, 61000.0, None);
        assert!(!e2.escape);
        let e3 =
            escape_after_failure(&cur(&e2.state), 0.0, 0.0, 0.0, "gate", false, 121000.0, None);
        assert!(e3.escape);
        let e4 = escape_after_failure(
            &cur(&e3.state),
            0.0,
            0.0,
            0.0,
            "gate",
            false,
            181000.0,
            Some(121000.0),
        );
        assert!(!e4.escape);

        let step = interact_step(true, None, 9021.0, 1000.0);
        assert!(!step.result && step.set_ready_at.is_some());
        let cleared = interact_step(false, step.set_ready_at, 9021.0, 5000.0);
        assert!(cleared.clear && !cleared.result);
    }

    #[test]
    fn test_supply_and_shopping_and_alt_npc_sort() {
        let req = supply_validate_req(true, true, true, true, true, 200.9, false);
        assert!(req.ok && req.amount == 200);
        let bad = supply_validate_req(true, true, true, true, true, 6000.0, false);
        assert_eq!(bad.reason.as_deref(), Some("invalid_supply_amount"));

        let offer = supply_validate_offer(true, false, 2, 10.0, 100.0);
        assert_eq!(offer.reason.as_deref(), Some("non_stackable_supply_amount"));

        let candidates = vec![
            AltNpcCandidate {
                source_id: 1.0,
                available: true,
                price: 500.0,
                loc_x: 100.0,
                loc_y: 0.0,
            },
            AltNpcCandidate {
                source_id: 2.0,
                available: true,
                price: 400.0,
                loc_x: 300.0,
                loc_y: 0.0,
            },
            AltNpcCandidate {
                source_id: 3.0,
                available: true,
                price: 400.0,
                loc_x: 50.0,
                loc_y: 0.0,
            },
        ];
        assert_eq!(shop_pick_alt_npc(0.0, 0.0, 600.0, &[1.0], &candidates), Some(2));
        assert_eq!(shop_pick_alt_npc(0.0, 0.0, 300.0, &[], &candidates), None);
    }

    #[test]
    fn test_party_combat_and_loot_and_archer() {
        let eval = party_combat_eval(&PartyCombatEvalIn {
            pull_active: true,
            puller_id: 10.0,
            pull_target_id: 99.0,
            ignore_travelling_puller: true,
            ignore_leader_selection: false,
            separated: false,
            ignore_target_ids: vec![],
            has_threat: true,
            threat_actor_id: 99.0,
            threat_target_id: 10.0,
            leader_target_id: 0.0,
            living_actions: vec![PartyCombatActionIn {
                member_idx: 1,
                member_actor_id: 10.0,
                target_id: 99.0,
            }],
            corpse_attacker_id: None,
        });
        assert!(!eval.active);

        let clear = loot_hazard_clearance(
            true,
            false,
            true,
            true,
            0.0,
            0.0,
            40.0,
            0.0,
            Some(40.0),
            Some(40.0),
            &[300.0],
            500.0,
        );
        assert_eq!(clear, 400.0);
        assert!(!loot_check_geometry(
            -200.0,
            0.0,
            0.0,
            200.0,
            0.0,
            0.0,
            0.0,
            0.0,
            false,
            &[LootNpcIn {
                x: 0.0,
                y: 50.0,
                clearance: 100.0
            }]
        ));

        assert!(archer_conserve_skills_eval(
            false,
            "archer",
            true,
            false,
            &[ArcherThreatNpcIn {
                npc_id: 1.0,
                victim_vulnerable: false,
                dist_to_victim: 200.0
            }]
        ));
        assert!(!archer_conserve_skills_eval(
            false,
            "archer",
            true,
            false,
            &[
                ArcherThreatNpcIn {
                    npc_id: 1.0,
                    victim_vulnerable: false,
                    dist_to_victim: 200.0
                },
                ArcherThreatNpcIn {
                    npc_id: 2.0,
                    victim_vulnerable: false,
                    dist_to_victim: 200.0
                }
            ]
        ));
    }

    #[test]
    fn test_competition_and_rebuff() {
        let side = comp_validate_side(
            true,
            true,
            Some("p1"),
            "hot",
            2,
            10.0,
            50.0,
            false,
            &[20.0, 10.0],
        );
        assert!(side.valid);
        assert_eq!(side.owner_idx, 1);
        assert_eq!(side.signature, "p1|50|10,20");

        let visit = rebuff_eval_visit(
            true,
            100.0,
            100.0,
            true,
            30598.0,
            "Newbie Guide",
            120.0,
            100.0,
            true,
            false,
            true,
            "Giran",
            100.0,
            100.0,
        );
        assert!(visit.valid);
        assert_eq!(visit.key, "newbie-guide:30598:Giran");
        assert_eq!(visit.town.as_deref(), Some("Giran"));
        assert!(rebuff_can_raise_buff_ended(
            true, false, false, false, false, false, false
        ));
        assert!(!rebuff_can_raise_buff_ended(
            true, true, false, false, false, false, false
        ));

        let tick_clear = comp_eval_tick(
            2000.0, true, false, false, 1500.0, true, false, true, false, false, false, false,
            false, 0.0, 0.0,
        );
        assert_eq!(tick_clear.action, "clear");
        let tick_move = comp_eval_tick(
            2000.0, true, false, false, 5000.0, true, false, true, true, false, false, false,
            false, 200.0, 1000.0,
        );
        assert_eq!(tick_move.action, "move");
        assert_eq!(tick_move.next_move_at, 3500.0);

        let (blk, clr) = comp_blocked_target(
            true, false, "", 0.0, false, true, 1500.0, 100.0, 100.0, 0.0, 200.0, 100.0, 0.0,
            2000.0,
        );
        assert!(!blk && clr);
        assert_eq!(comp_resolve_action("avoid", false), ("yield", true, false));
        assert_eq!(comp_resolve_action("avoid", true), ("avoid", false, true));
    }

    #[test]
    fn test_town_at_and_companion_transit_and_mob_comp() {
        let respawns = vec![TownSpawnPoint {
            name: "Giran".to_string(),
            loc_x: 83400.0,
            loc_y: 147900.0,
            loc_z: -3400.0,
        }];
        let services = vec![TownServiceSpawn {
            town: "Dion".to_string(),
            loc_x: 15000.0,
            loc_y: 142000.0,
            loc_z: -2700.0,
        }];
        assert_eq!(
            town_at(83500.0, 148000.0, -3400.0, None, 0.0, &respawns, &services).as_deref(),
            Some("Giran")
        );
        assert_eq!(
            town_at(15100.0, 142100.0, -2700.0, None, 0.0, &respawns, &services).as_deref(),
            Some("Dion")
        );
        assert_eq!(
            town_at(83500.0, 148000.0, -12000.0, Some("Giran"), -3400.0, &respawns, &services),
            None
        );
        assert_eq!(
            route_town(
                None,
                80000.0,
                147900.0,
                Some("Giran"),
                83400.0,
                147900.0,
                &["Giran".to_string()]
            )
            .as_deref(),
            Some("Giran")
        );
        assert_eq!(
            route_town(
                None,
                0.0,
                0.0,
                Some("Giran"),
                83400.0,
                147900.0,
                &["Giran".to_string()]
            ),
            None
        );

        let ct_start = comp_transit_eval_tick(
            1000.0, false, "", "", 0.0, true, "TI", "Giran", false, false, None,
        );
        assert_eq!(ct_start.action, "start");
        let ct_exh = comp_transit_eval_tick(
            1000.0,
            true,
            "TI",
            "Giran",
            0.0,
            true,
            "TI",
            "Giran",
            false,
            false,
            Some("exhausted"),
        );
        assert_eq!(ct_exh.action, "exhausted");
        assert_eq!(ct_exh.retry_at, Some(6000.0));

        let mc = mob_comp_eval_step(
            true,
            true,
            true,
            true,
            false,
            true,
            false,
            false,
            true,
            true,
            0.8,
            "Rival\nBot",
        );
        assert_eq!(mc.status, "revenge");
        assert!(mc.need_memory_event && mc.consider_revenge && mc.assertive);
        assert_eq!(mc.clean_name, "RivalBot");
    }

    #[test]
    fn test_supply_and_shop_edge_cases() {
        let rcpt = supply_eval_receipt(true, false, "completed", true);
        assert!(rcpt.ok && !rcpt.pending);
        let step = supply_eval_purchase_step(true, "configured_store", false, true, 12.0, 10.0, true);
        assert!(!step.ok);
        assert_eq!(step.reason.as_deref(), Some("configured_store_price_changed"));
        assert_eq!(supply_classify_error("Not enough Adena!"), "not_enough_adena");
        assert!(supply_match_board_offer(1.0, 2.0, 50.0, 10.0, 1.0, 2.0, 20.0, 10.0));

        let auto = shop_eval_auto_leaf(
            true,
            "shopping",
            1.0,
            Some("Giran"),
            "Giran",
            0.0,
            &[],
            2.0,
            0.5,
            false,
            true,
            0.0,
            Some(500.0),
            800.0,
        );
        assert_eq!(auto.mode, "search");
        assert_eq!(auto.budget, 400.0);
        assert!(shop_accept_hot_offer(2.0, 2.0, "afk_bot_store", false, Some("afk_bot_store")));
        assert!(!shop_accept_hot_offer(1.0, 2.0, "afk_bot_store", false, Some("afk_bot_store")));
        assert!(shop_can_reuse_prev("market", 1.0, 7.0, &[], 0.0, 1.0, true));
    }
}
