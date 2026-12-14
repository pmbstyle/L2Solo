//! Pure-safe domain kernels for hot actor LOD policy, PvP revenge, bot party
//! availability, party class tactics, hot bot policy overlay, and personal
//! gear progression.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::{clamp, f64_cmp_asc, f64_cmp_desc, js_round};

// ===========================================================================
// 1. HotActorLodPolicy (`bot_hot_lod_*`)
// ===========================================================================

pub const LOD_FULL_ENTER_RADIUS: f64 = 3500.0;
pub const LOD_FULL_EXIT_RADIUS: f64 = 4000.0;
pub const LOD_PROMOTION_HOLD_MS: f64 = 8000.0;
pub const LOD_PLAYER_THREAT_HOLD_MS: f64 = 10000.0;
pub const LOD_FULL_AMBIENT_TICK_MS: f64 = 3000.0;
pub const LOD_FAR_VISIBLE_TICK_MS: f64 = 7000.0;
pub const LOD_PRELOAD_TICK_MS: f64 = 30000.0;
pub const LOD_FAR_VISIBLE_STATUS_MS: f64 = 15000.0;
pub const LOD_FULL_STATUS_MS: f64 = 3000.0;
pub const LOD_FAR_VISIBLE_TICK_BUDGET_MS: f64 = 6.0;
pub const LOD_TICK_DURATIONS_CAP: usize = 1024;
pub const LOD_STATUS_DURATIONS_CAP: usize = 512;
pub const LOD_SUBSYSTEM_DURATIONS_CAP: usize = 512;
pub const DIAGNOSTIC_KEY_LIMIT: usize = 64;
pub const DIAGNOSTIC_KEY_CHARS: usize = 96;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HotLodConstants {
    pub full_enter_radius: f64,
    pub full_exit_radius: f64,
    pub promotion_hold_ms: f64,
    pub player_threat_hold_ms: f64,
    pub full_ambient_tick_ms: f64,
    pub far_visible_tick_ms: f64,
    pub preload_tick_ms: f64,
    pub far_visible_status_ms: f64,
    pub full_status_ms: f64,
    pub far_visible_tick_budget_ms: f64,
}

pub fn hot_lod_constants() -> HotLodConstants {
    HotLodConstants {
        full_enter_radius: LOD_FULL_ENTER_RADIUS,
        full_exit_radius: LOD_FULL_EXIT_RADIUS,
        promotion_hold_ms: LOD_PROMOTION_HOLD_MS,
        player_threat_hold_ms: LOD_PLAYER_THREAT_HOLD_MS,
        full_ambient_tick_ms: LOD_FULL_AMBIENT_TICK_MS,
        far_visible_tick_ms: LOD_FAR_VISIBLE_TICK_MS,
        preload_tick_ms: LOD_PRELOAD_TICK_MS,
        far_visible_status_ms: LOD_FAR_VISIBLE_STATUS_MS,
        full_status_ms: LOD_FULL_STATUS_MS,
        far_visible_tick_budget_ms: LOD_FAR_VISIBLE_TICK_BUDGET_MS,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct HotLodPromoteResult {
    pub promoted_until: f64,
    pub count_increment: bool,
}

pub fn hot_lod_promote_state(
    promoted_until: f64,
    last_promotion_reason: Option<&str>,
    reason: Option<&str>,
    now: f64,
) -> HotLodPromoteResult {
    let was_promoted = promoted_until > now;
    let changed_reason = last_promotion_reason != reason;
    let target_until = now + LOD_PROMOTION_HOLD_MS;
    let next_until = if promoted_until.is_nan() || target_until.is_nan() {
        f64::NAN
    } else {
        promoted_until.max(target_until)
    };
    HotLodPromoteResult {
        promoted_until: next_until,
        count_increment: !was_promoted || changed_reason,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HotLodPlayerRef {
    pub player_id: f64,
    pub dest_id: f64,
}

#[inline]
fn js_truthy_num(v: f64) -> bool {
    !v.is_nan() && v != 0.0
}

pub fn hot_lod_match_player_context(
    bot_id: f64,
    current_target_id: f64,
    incoming_threat_id: f64,
    incoming_recent: bool,
    players: &[HotLodPlayerRef],
) -> Option<&'static str> {
    let bot_id_nonzero = js_truthy_num(bot_id);
    for p in players {
        if js_truthy_num(p.player_id) && current_target_id == p.player_id {
            return Some("player_target");
        }
        if js_truthy_num(p.player_id) && incoming_recent && incoming_threat_id == p.player_id {
            return Some("player_damage");
        }
        if bot_id_nonzero && p.dest_id == bot_id {
            return Some("player_selected");
        }
    }
    None
}

#[derive(Debug, Clone, PartialEq)]
pub struct HotLodEvaluateInput {
    pub combat: bool,
    pub autopilot_permissions: bool,
    pub promoted_until: f64,
    pub last_promotion_reason: Option<String>,
    pub prev_tier: String,
    pub nearest_distance: f64,
    pub client_visibility_radius: f64,
    pub keep_hot_radius: f64,
    pub has_real_players: bool,
    pub now: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HotLodEvaluateOutput {
    pub tier: &'static str,
    pub reason: String,
    pub rounded_distance: Option<f64>,
    pub player_visible: bool,
    pub high_risk: bool,
    pub held_promotion: bool,
}

pub fn hot_lod_evaluate_tier(input: &HotLodEvaluateInput) -> HotLodEvaluateOutput {
    let held_promotion = input.promoted_until > input.now;
    let d = input.nearest_distance;
    let prev_full = input.prev_tier == "full";

    let (tier, reason): (&'static str, String) = if input.combat {
        ("full", "combat".to_string())
    } else if input.autopilot_permissions {
        ("full", "player_autopilot".to_string())
    } else if held_promotion {
        let r = input
            .last_promotion_reason
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or("promotion_hold")
            .to_string();
        ("full", r)
    } else if d <= LOD_FULL_ENTER_RADIUS || (prev_full && d <= LOD_FULL_EXIT_RADIUS) {
        let r = if prev_full && d > LOD_FULL_ENTER_RADIUS {
            "distance_hysteresis"
        } else {
            "near_player"
        };
        ("full", r.to_string())
    } else if d <= input.client_visibility_radius {
        ("visible", "far_visible".to_string())
    } else if d <= input.keep_hot_radius {
        ("visible", "out_of_view".to_string())
    } else {
        let r = if input.has_real_players {
            "outer_preload"
        } else {
            "no_real_players"
        };
        ("preload", r.to_string())
    };

    HotLodEvaluateOutput {
        tier,
        reason,
        rounded_distance: if d.is_finite() {
            Some(js_round(d))
        } else {
            None
        },
        player_visible: d <= input.client_visibility_radius,
        high_risk: held_promotion || input.combat,
        held_promotion,
    }
}

pub fn hot_lod_tick_interval(
    tier: &str,
    high_risk: bool,
    nearest_player_distance: f64,
    rand_unit: f64,
) -> f64 {
    if tier == "preload" {
        return LOD_PRELOAD_TICK_MS;
    }
    if tier == "visible" {
        return LOD_FAR_VISIBLE_TICK_MS;
    }
    if high_risk || nearest_player_distance <= 1200.0 {
        return 1000.0 + rand_unit * 200.0;
    }
    LOD_FULL_AMBIENT_TICK_MS
}

pub fn hot_lod_should_refresh_status(
    tier: &str,
    has_bot_status: bool,
    last_status_at: f64,
    now: f64,
) -> bool {
    if tier == "preload" {
        return false;
    }
    if !has_bot_status {
        return true;
    }
    let interval = if tier == "visible" {
        LOD_FAR_VISIBLE_STATUS_MS
    } else {
        LOD_FULL_STATUS_MS
    };
    (now - last_status_at) >= interval
}

pub fn hot_lod_budget_exceeded(tier: &str, tick_started_at: f64, now: f64) -> bool {
    tier == "visible" && (now - tick_started_at) >= LOD_FAR_VISIBLE_TICK_BUDGET_MS
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HotLodStats {
    pub count: u32,
    pub avg_ms: f64,
    pub p95_ms: f64,
    pub max_ms: f64,
}

pub fn hot_lod_stats(values: &[f64]) -> HotLodStats {
    if values.is_empty() {
        return HotLodStats {
            count: 0,
            avg_ms: 0.0,
            p95_ms: 0.0,
            max_ms: 0.0,
        };
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| f64_cmp_asc(*a, *b));
    let sum: f64 = sorted.iter().copied().sum();
    let len = sorted.len();
    let p95_idx = ((len as f64 * 0.95).ceil() as usize)
        .saturating_sub(1)
        .min(len - 1);
    HotLodStats {
        count: len as u32,
        avg_ms: js_round(sum / len as f64),
        p95_ms: js_round(sorted[p95_idx]),
        max_ms: js_round(sorted[len - 1]),
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct HotLodCounters {
    pub full_ticks: f64,
    pub visible_ticks: f64,
    pub preload_ticks: f64,
    pub deferrals: f64,
    pub promotions: f64,
    pub status_refreshes: f64,
    pub packet_broadcasts: f64,
    pub packet_skips: f64,
    pub packet_recipients: f64,
    pub packet_bytes: f64,
}

impl HotLodCounters {
    fn delta_from(&self, prev: &Self) -> Self {
        Self {
            full_ticks: self.full_ticks - prev.full_ticks,
            visible_ticks: self.visible_ticks - prev.visible_ticks,
            preload_ticks: self.preload_ticks - prev.preload_ticks,
            deferrals: self.deferrals - prev.deferrals,
            promotions: self.promotions - prev.promotions,
            status_refreshes: self.status_refreshes - prev.status_refreshes,
            packet_broadcasts: self.packet_broadcasts - prev.packet_broadcasts,
            packet_skips: self.packet_skips - prev.packet_skips,
            packet_recipients: self.packet_recipients - prev.packet_recipients,
            packet_bytes: self.packet_bytes - prev.packet_bytes,
        }
    }
}

#[derive(Debug, Clone, Default)]
struct DiagnosticSubsystemEntry {
    durations: VecDeque<f64>,
    items: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HotLodSubsystemStats {
    pub count: u32,
    pub avg_ms: f64,
    pub p95_ms: f64,
    pub max_ms: f64,
    pub items: f64,
}

#[derive(Debug, Clone, Default)]
pub struct HotLodTelemetry {
    pub counters: HotLodCounters,
    pub last: HotLodCounters,
    tick_durations: VecDeque<f64>,
    status_durations: VecDeque<f64>,
    subsystems: HashMap<String, DiagnosticSubsystemEntry>,
    subsystem_order: Vec<String>,
}

#[inline]
fn sanitize_nonneg_num(v: f64) -> f64 {
    if v.is_nan() || v <= 0.0 {
        0.0
    } else {
        v
    }
}

fn diagnostic_key(existing: &HashMap<String, DiagnosticSubsystemEntry>, raw: &str) -> String {
    let units: Vec<u16> = raw.encode_utf16().take(DIAGNOSTIC_KEY_CHARS).collect();
    let key = String::from_utf16_lossy(&units);
    if existing.contains_key(&key) || existing.len() < DIAGNOSTIC_KEY_LIMIT - 1 {
        key
    } else {
        "other".to_string()
    }
}

impl HotLodTelemetry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record_promotion(&mut self) {
        self.counters.promotions += 1.0;
    }

    pub fn record_deferral(&mut self) {
        self.counters.deferrals += 1.0;
    }

    pub fn record_status_refresh(&mut self, duration_ms: f64) {
        self.counters.status_refreshes += 1.0;
        self.status_durations
            .push_back(sanitize_nonneg_num(duration_ms));
        if self.status_durations.len() > LOD_STATUS_DURATIONS_CAP {
            self.status_durations.pop_front();
        }
    }

    pub fn record_tick(&mut self, tier: &str, duration_ms: f64) {
        match tier {
            "full" => self.counters.full_ticks += 1.0,
            "visible" => self.counters.visible_ticks += 1.0,
            _ => self.counters.preload_ticks += 1.0,
        }
        self.tick_durations
            .push_back(sanitize_nonneg_num(duration_ms));
        if self.tick_durations.len() > LOD_TICK_DURATIONS_CAP {
            self.tick_durations.pop_front();
        }
    }

    pub fn record_packet_broadcast(&mut self, recipients: f64, bytes: f64) {
        let count = sanitize_nonneg_num(recipients);
        if count == 0.0 {
            self.counters.packet_skips += 1.0;
            return;
        }
        self.counters.packet_broadcasts += 1.0;
        self.counters.packet_recipients += count;
        self.counters.packet_bytes += sanitize_nonneg_num(bytes) * count;
    }

    pub fn record_subsystem(&mut self, name: &str, duration_ms: f64, items: f64) {
        let raw = if name.is_empty() { "unknown" } else { name };
        let key = diagnostic_key(&self.subsystems, raw);
        if !self.subsystems.contains_key(&key) {
            self.subsystem_order.push(key.clone());
        }
        let entry = self.subsystems.entry(key).or_default();
        entry.durations.push_back(sanitize_nonneg_num(duration_ms));
        if entry.durations.len() > LOD_SUBSYSTEM_DURATIONS_CAP {
            entry.durations.pop_front();
        }
        entry.items += sanitize_nonneg_num(items);
    }

    pub fn snapshot(
        &mut self,
    ) -> (
        HotLodCounters,
        HotLodCounters,
        HotLodStats,
        HotLodStats,
        Vec<(String, HotLodSubsystemStats)>,
    ) {
        let delta = self.counters.delta_from(&self.last);
        self.last = self.counters.clone();

        let tick_slice: Vec<f64> = self.tick_durations.iter().copied().collect();
        let status_slice: Vec<f64> = self.status_durations.iter().copied().collect();
        let tick = hot_lod_stats(&tick_slice);
        let status = hot_lod_stats(&status_slice);

        let mut subsystems = Vec::with_capacity(self.subsystem_order.len());
        for name in &self.subsystem_order {
            if let Some(entry) = self.subsystems.get(name) {
                let d: Vec<f64> = entry.durations.iter().copied().collect();
                let s = hot_lod_stats(&d);
                subsystems.push((
                    name.clone(),
                    HotLodSubsystemStats {
                        count: s.count,
                        avg_ms: s.avg_ms,
                        p95_ms: s.p95_ms,
                        max_ms: s.max_ms,
                        items: entry.items,
                    },
                ));
            }
        }

        self.tick_durations.clear();
        self.status_durations.clear();
        self.subsystems.clear();
        self.subsystem_order.clear();

        (self.counters.clone(), delta, tick, status, subsystems)
    }
}

// ===========================================================================
// 2. BotRevenge (`bot_revenge_*`)
// ===========================================================================

pub const REVENGE_ENCOUNTER_MS: f64 = 30000.0;
pub const REVENGE_PLAYERS_A_STAY: u32 = 32;
pub const REVENGE_MAX_TARGET_NAME_LEN: usize = 24;

#[inline]
pub fn revenge_still_wanted(
    reason: &str,
    chance: f64,
    revenge_roll: f64,
    starts_no_fight: bool,
) -> bool {
    if reason == "revenge" {
        chance > revenge_roll
    } else {
        !starts_no_fight
    }
}

pub fn revenge_allows_precheck(
    has_objective: bool,
    same_target: bool,
    expires_at: f64,
    now: f64,
    eligible: bool,
    distance: f64,
    party_radius: f64,
    reason: &str,
) -> &'static str {
    if !has_objective
        || !same_target
        || !(expires_at > now)
        || !eligible
        || !(distance <= party_radius)
    {
        return "false";
    }
    match reason {
        "clan_war" => "check_clan_war",
        "continued_encounter" => "check_continued",
        _ => "check_participation",
    }
}

pub fn revenge_allows_continued(
    encounter_expires_at: f64,
    now: f64,
    encounter_reason: &str,
    mutual_war: bool,
    own_id: f64,
    target_id: f64,
    sides: &[Vec<f64>],
    own_role: Option<&str>,
) -> bool {
    if !(encounter_expires_at > now) {
        return false;
    }
    if encounter_reason == "clan_war" && !mutual_war {
        return false;
    }
    let Some(own_side_idx) = sides.iter().position(|s| s.contains(&own_id)) else {
        return false;
    };
    let target_in_other = sides
        .iter()
        .enumerate()
        .any(|(i, s)| i != own_side_idx && s.contains(&target_id));
    if !target_in_other {
        return false;
    }
    matches!(own_role, Some("initiator" | "target" | "support"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RevengeParticipationDecision {
    pub allowed: bool,
    pub block_participation: bool,
}

pub fn revenge_allows_participation(
    started: bool,
    participation_valid: bool,
    still_wanted: bool,
    participation_supports: bool,
    is_initiator: bool,
    same_party_with_initiator: bool,
) -> RevengeParticipationDecision {
    if !started && !participation_valid {
        return RevengeParticipationDecision {
            allowed: false,
            block_participation: true,
        };
    }
    if !started && !still_wanted {
        return RevengeParticipationDecision {
            allowed: false,
            block_participation: true,
        };
    }
    RevengeParticipationDecision {
        allowed: participation_supports && (is_initiator || same_party_with_initiator),
        block_participation: false,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn revenge_pending_precheck(
    expires_at: f64,
    now: f64,
    has_defense: bool,
    has_revenge: bool,
    plan: &str,
    eligible: bool,
    distance: f64,
    notice_radius: f64,
    has_threats: bool,
) -> &'static str {
    if !(expires_at > now)
        || has_defense
        || has_revenge
        || !matches!(plan, "hunting" | "following" | "resting")
        || !eligible
        || !(distance <= notice_radius)
        || has_threats
    {
        "clear"
    } else {
        "ok"
    }
}

pub fn revenge_pending_post_speak(attack: bool, defense_action: &str) -> bool {
    attack && defense_action == "fight"
}

#[derive(Debug, Clone, PartialEq)]
pub struct RevengeReadyInput {
    pub is_bot: bool,
    pub arena_ephemeral: bool,
    pub static_service: bool,
    pub party_companion: bool,
    pub has_pvp_defense: bool,
    pub has_pvp_revenge: bool,
    pub aggressors_count: u32,
    pub has_pending_provocation: bool,
    pub plan: String,
    pub reason: String,
    pub clan_war_enabled: bool,
    pub has_follow_player_session: bool,
    pub has_pvp_encounter: bool,
    pub can_use_basic_action: bool,
}

pub fn revenge_ready(input: &RevengeReadyInput) -> bool {
    input.is_bot
        && !input.arena_ephemeral
        && !input.static_service
        && !input.party_companion
        && !input.has_pvp_defense
        && !input.has_pvp_revenge
        && input.aggressors_count == 0
        && !input.has_pending_provocation
        && matches!(input.plan.as_str(), "hunting" | "resting" | "following")
        && (input.reason != "clan_war"
            || (input.clan_war_enabled
                && !input.has_follow_player_session
                && !input.has_pvp_encounter))
        && input.can_use_basic_action
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RevengeWarAllyInput {
    pub same_as_initiator: bool,
    pub is_bot: bool,
    pub party_companion: bool,
    pub has_follow_player_session: bool,
    pub static_service: bool,
    pub arena_ephemeral: bool,
    pub has_pvp_defense: bool,
    pub has_pvp_revenge: bool,
    pub has_pvp_encounter: bool,
    pub eligible: bool,
    pub mutual_war: bool,
    pub distance: f64,
    pub party_radius: f64,
}

pub fn revenge_war_ally(input: &RevengeWarAllyInput) -> bool {
    input.same_as_initiator
        || (input.is_bot
            && !input.party_companion
            && !input.has_follow_player_session
            && !input.static_service
            && !input.arena_ephemeral
            && !input.has_pvp_defense
            && !input.has_pvp_revenge
            && !input.has_pvp_encounter
            && input.eligible
            && input.mutual_war
            && input.distance <= input.party_radius)
}

pub fn revenge_meet_gate(
    ready: bool,
    eligible: bool,
    distance: f64,
    notice_radius: f64,
    reason: &str,
    mutual_war: bool,
) -> Option<&'static str> {
    if !ready {
        return Some("not_ready");
    }
    if !eligible {
        return Some("not_eligible");
    }
    if !(distance <= notice_radius) {
        return Some("too_far");
    }
    if reason == "clan_war" && !mutual_war {
        return Some("no_war");
    }
    None
}

pub fn revenge_provocation_templates(reason: &str) -> Vec<&'static str> {
    match reason {
        "revenge" => vec![
            "{0}, we still have a score to settle.",
            "I remember what you did, {0}.",
            "Remember me, {0}? I haven't forgotten.",
        ],
        "clan_war" => vec![
            "{0}, your clan picked this war.",
            "For the clan, {0}!",
        ],
        _ => Vec::new(),
    }
}

pub fn revenge_sanitize_name(raw: &str) -> String {
    let mut out = String::new();
    let mut utf16_len = 0usize;
    for c in raw.chars() {
        if ('\x00'..='\x1f').contains(&c) {
            continue;
        }
        let cu = c.len_utf16();
        if utf16_len + cu > REVENGE_MAX_TARGET_NAME_LEN {
            break;
        }
        out.push(c);
        utf16_len += cu;
    }
    out
}

pub fn revenge_meet_outcome(started: bool, has_pending: bool) -> &'static str {
    if started {
        "started"
    } else if has_pending {
        "pending"
    } else {
        "refused"
    }
}

#[allow(clippy::too_many_arguments)]
pub fn revenge_player_seen_gate(
    has_session: bool,
    is_bot: bool,
    has_player: bool,
    same_actor: bool,
    target_is_bot: bool,
    current_stay: Option<f64>,
    stay: f64,
    already_judged: bool,
    judged_count: u32,
) -> &'static str {
    if !has_session || !is_bot || !has_player || same_actor || target_is_bot {
        return "skip";
    }
    let same_stay = current_stay == Some(stay);
    if !same_stay {
        return "reset_and_add";
    }
    if already_judged {
        return "skip";
    }
    if judged_count >= REVENGE_PLAYERS_A_STAY {
        return "capped";
    }
    "add"
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RevengeOnAttackMemberInput {
    pub is_bot: bool,
    pub same_as_attacker: bool,
    pub participation_supports: bool,
    pub static_service: bool,
    pub arena_ephemeral: bool,
    pub same_objective: bool,
    pub has_participation: bool,
    pub participation_available: bool,
    pub eligible: bool,
    pub distance: f64,
    pub party_radius: f64,
    pub has_pvp_defense: bool,
    pub has_pending_provocation: bool,
    pub can_use_basic_action: bool,
    pub has_other_revenge: bool,
}

pub fn revenge_on_attack_member_eligible(input: &RevengeOnAttackMemberInput) -> bool {
    input.is_bot
        && !input.same_as_attacker
        && input.participation_supports
        && !input.static_service
        && !input.arena_ephemeral
        && (input.same_objective || !input.has_participation || input.participation_available)
        && input.eligible
        && input.distance <= input.party_radius
        && !input.has_pvp_defense
        && !input.has_pending_provocation
        && input.can_use_basic_action
        && !input.has_other_revenge
}

// ===========================================================================
// 3. BotAvailability (`bot_avail_*`)
// ===========================================================================

pub const AVAIL_MAX_LEVEL_GAP: f64 = 12.0;

pub fn avail_reason_template(reason: &str) -> String {
    match reason {
        "available" => "available",
        "missing_actor" => "missing actor",
        "player_dead" => "you are dead",
        "bot_dead" => "dead",
        "already_grouped" => "already grouped",
        "const_party_changed" => "that invitation is no longer active",
        "merchant_duty" => "merchant duty",
        "relationship_unloaded" => "give me a moment before we decide",
        "relationship_hostile" => "we still have a conflict to settle",
        "recently_abandoned" => "recently abandoned",
        "level_gap_too_large" => "level gap too large",
        "prefers_solo" => "prefers a solo run for now",
        "hunting_target" => "busy fighting",
        "in_transit" => "traveling right now",
        "pk_encounter_only" => "busy hunting players",
        other => other,
    }
    .to_string()
}

pub fn avail_social_refusal(trust: f64, hostility: f64) -> Option<&'static str> {
    if trust <= -6.0 || hostility >= 10.0 {
        Some("relationship_hostile")
    } else {
        None
    }
}

pub fn avail_catalog_key(id: f64, name: &str) -> String {
    if id > 0.0 {
        if id.fract() == 0.0 && id.abs() < 9_007_199_254_740_991.0 {
            return format!("id:{}", id as i64);
        }
        return format!("id:{id}");
    }
    let trimmed = name.trim().to_lowercase();
    if trimmed.is_empty() {
        String::new()
    } else {
        format!("name:{trimmed}")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AvailDecideInput {
    pub static_service: bool,
    pub const_party: bool,
    pub const_party_current: bool,
    pub clan_leader: bool,
    pub already_grouped: bool,
    pub relationship_reason: Option<String>,
    pub memory_trust: f64,
    pub memory_hostility: f64,
    pub bot_level: f64,
    pub player_level: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AvailDecideOutput {
    pub available: bool,
    pub reason: String,
    pub reason_template: String,
}

pub fn avail_decide_reason(input: &AvailDecideInput) -> AvailDecideOutput {
    let reason: String = if input.static_service {
        "merchant_duty".to_string()
    } else if input.const_party && !input.const_party_current {
        "const_party_changed".to_string()
    } else if input.clan_leader || input.const_party {
        "available".to_string()
    } else if input.already_grouped {
        "already_grouped".to_string()
    } else if let Some(ref rel_reason) = input.relationship_reason {
        if !rel_reason.is_empty() {
            rel_reason.clone()
        } else if avail_social_refusal(input.memory_trust, input.memory_hostility).is_some() {
            "relationship_hostile".to_string()
        } else if (input.bot_level - input.player_level).abs() > AVAIL_MAX_LEVEL_GAP {
            "level_gap_too_large".to_string()
        } else {
            "available".to_string()
        }
    } else if avail_social_refusal(input.memory_trust, input.memory_hostility).is_some() {
        "relationship_hostile".to_string()
    } else if (input.bot_level - input.player_level).abs() > AVAIL_MAX_LEVEL_GAP {
        "level_gap_too_large".to_string()
    } else {
        "available".to_string()
    };

    let reason_template = avail_reason_template(&reason);
    AvailDecideOutput {
        available: reason == "available",
        reason,
        reason_template,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AvailRankEntry {
    pub index: u32,
    pub available: bool,
    pub distance: Option<f64>,
}

pub fn avail_rank_list(entries: &[AvailRankEntry]) -> Vec<u32> {
    let mut list = entries.to_vec();
    list.sort_by(|a, b| {
        b.available.cmp(&a.available).then_with(|| {
            let da = a.distance.unwrap_or(9_007_199_254_740_991.0);
            let db = b.distance.unwrap_or(9_007_199_254_740_991.0);
            f64_cmp_asc(da, db)
        })
    });
    list.into_iter().map(|e| e.index).collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct AvailCatalogItem {
    pub id: f64,
    pub name: String,
    pub eligible: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailCatalogFilterResult {
    pub hot_indices: Vec<u32>,
    pub cold_indices: Vec<u32>,
}

pub fn avail_filter_catalog(
    hot_all: &[AvailCatalogItem],
    cold_all: &[AvailCatalogItem],
) -> AvailCatalogFilterResult {
    let mut hot_keys = HashSet::new();
    let mut hot_names = HashSet::new();
    for item in hot_all {
        let key = avail_catalog_key(item.id, &item.name);
        let name = item.name.trim().to_lowercase();
        if !key.is_empty() {
            hot_keys.insert(key);
        }
        if !name.is_empty() {
            hot_names.insert(name);
        }
    }

    let mut hot_indices = Vec::new();
    for (idx, item) in hot_all.iter().enumerate() {
        if item.eligible && !item.name.is_empty() {
            hot_indices.push(idx as u32);
        }
    }

    let mut cold_indices = Vec::new();
    for (idx, item) in cold_all.iter().enumerate() {
        if !item.eligible || item.name.is_empty() {
            continue;
        }
        let key = avail_catalog_key(item.id, &item.name);
        let name = item.name.trim().to_lowercase();
        let key_ok = key.is_empty() || !hot_keys.contains(&key);
        let name_ok = name.is_empty() || !hot_names.contains(&name);
        if key_ok && name_ok {
            cold_indices.push(idx as u32);
        }
    }

    AvailCatalogFilterResult {
        hot_indices,
        cold_indices,
    }
}

// ===========================================================================
// 4. PartyClassTactics (`bot_party_class_tactics_*`)
// ===========================================================================

pub const DESTROYER_CLASS_ID: i32 = 46;

pub fn tactics_third_class_parent(class_id: i32) -> Option<i32> {
    match class_id {
        88 => Some(2),
        89 => Some(3),
        90 => Some(5),
        91 => Some(6),
        92 => Some(9),
        93 => Some(8),
        94 => Some(12),
        95 => Some(13),
        96 => Some(14),
        97 => Some(16),
        98 => Some(17),
        99 => Some(20),
        100 => Some(21),
        101 => Some(23),
        102 => Some(24),
        103 => Some(27),
        104 => Some(28),
        105 => Some(30),
        106 => Some(33),
        107 => Some(34),
        108 => Some(36),
        109 => Some(37),
        110 => Some(40),
        111 => Some(41),
        112 => Some(43),
        113 => Some(46),
        114 => Some(48),
        115 => Some(51),
        116 => Some(52),
        117 => Some(55),
        118 => Some(57),
        _ => None,
    }
}

pub fn tactics_lineage_class_id(class_id: f64) -> f64 {
    if class_id.is_finite() && class_id.fract() == 0.0 && class_id >= 0.0 && class_id <= 1000.0 {
        if let Some(parent) = tactics_third_class_parent(class_id as i32) {
            return parent as f64;
        }
    }
    class_id
}

pub fn tactics_has_equipped_shield(armor_kinds: &[String]) -> bool {
    armor_kinds.iter().any(|k| k == "Armor.Shield")
}

#[inline]
pub fn tactics_ratio(value: f64, max: f64) -> f64 {
    let v = if value.is_nan() || value == 0.0 {
        0.0
    } else {
        value
    };
    let m = if max.is_nan() || max == 0.0 { 1.0 } else { max };
    let denom = if m > 1.0 { m } else { 1.0 };
    v / denom
}

#[derive(Debug, Clone, PartialEq)]
pub struct TacticsSelfCandidate {
    pub skill_id: u32,
    pub reserve_ratio: f64,
    pub reason: &'static str,
}

#[allow(clippy::too_many_arguments)]
pub fn tactics_self_action_candidates(
    role: &str,
    class_id: f64,
    hp: f64,
    max_hp: f64,
    active_mobs: u32,
    raid_boss: bool,
    has_ud: bool,
    anchored: bool,
) -> Vec<TacticsSelfCandidate> {
    let hp_ratio = tactics_ratio(hp, max_hp);
    let mut out = Vec::new();

    if role == "tank" || (raid_boss && has_ud) {
        if (active_mobs >= 2 || raid_boss) && anchored && hp_ratio < 0.45 {
            out.push(TacticsSelfCandidate {
                skill_id: 110,
                reserve_ratio: 0.05,
                reason: "multiple_mobs_low_hp",
            });
        }
        if active_mobs > 0 && hp_ratio < 0.85 {
            out.push(TacticsSelfCandidate {
                skill_id: 82,
                reserve_ratio: 0.25,
                reason: "tank_defensive_stance",
            });
        }
    }

    let lineage = tactics_lineage_class_id(class_id);
    if role == "dps" && (lineage == 45.0 || lineage == DESTROYER_CLASS_ID as f64) {
        if hp_ratio < 0.55 {
            out.push(TacticsSelfCandidate {
                skill_id: 121,
                reserve_ratio: 0.05,
                reason: "destroyer_battle_roar",
            });
        }
        if hp_ratio <= 0.30 {
            if active_mobs >= 2 {
                out.push(TacticsSelfCandidate {
                    skill_id: 139,
                    reserve_ratio: 0.05,
                    reason: "destroyer_guts",
                });
            } else {
                out.push(TacticsSelfCandidate {
                    skill_id: 176,
                    reserve_ratio: 0.05,
                    reason: "destroyer_frenzy",
                });
            }
        }
    }

    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct TacticsActiveEffect {
    pub id: f64,
    pub key: String,
    pub stack_family: String,
}

pub fn tactics_is_effect_active(
    skill_id: f64,
    skill_effect: &str,
    skill_stack_family: Option<&str>,
    all_effects: &[TacticsActiveEffect],
    non_debuff_effects: &[TacticsActiveEffect],
) -> bool {
    if skill_stack_family == Some("OrcBuff")
        && all_effects.iter().any(|e| e.stack_family == "OrcBuff")
    {
        return true;
    }
    let effect_lower = skill_effect.to_lowercase();
    non_debuff_effects.iter().any(|entry| {
        let entry_id = if entry.id.is_nan() { 0.0 } else { entry.id };
        entry_id == skill_id
            || (!effect_lower.is_empty() && entry.key.to_lowercase() == effect_lower)
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TacticsPoint {
    pub index: u32,
    pub x: f64,
    pub y: f64,
}

pub fn tactics_in_radius_count(
    actor_x: f64,
    actor_y: f64,
    radius: f64,
    points: &[TacticsPoint],
) -> u32 {
    let r = if radius.is_nan() || radius <= 0.0 {
        0.0
    } else {
        radius
    };
    let mut count = 0u32;
    for p in points {
        let dist = (actor_x - p.x).hypot(actor_y - p.y);
        if dist <= r {
            count += 1;
        }
    }
    count
}

pub fn tactics_should_tank_stun(threats_len: u32, protected_role: Option<&str>) -> bool {
    threats_len >= 2 || matches!(protected_role, Some("leader" | "healer" | "buffer"))
}

pub fn tactics_pick_nearest(
    actor_x: f64,
    actor_y: f64,
    candidates: &[TacticsPoint],
) -> Option<u32> {
    if candidates.is_empty() {
        return None;
    }
    let mut with_dist: Vec<(u32, f64)> = candidates
        .iter()
        .map(|c| (c.index, (actor_x - c.x).hypot(actor_y - c.y)))
        .collect();
    with_dist.sort_by(|a, b| f64_cmp_asc(a.1, b.1));
    Some(with_dist[0].0)
}

#[derive(Debug, Clone, PartialEq)]
pub struct TacticsSkillInput {
    pub index: u32,
    pub target_kind: String,
    pub skill_type: String,
    pub effect: String,
    pub effect_type: String,
    pub source_target: String,
    pub requires_item_kind: String,
    pub not_used_in_c4: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TacticsRaidPlan {
    pub reserve_ratio: f64,
    pub skill_indices: Vec<u32>,
}

pub fn tactics_raid_cc_plan(
    role: &str,
    has_shield: bool,
    effect_skill_type: &str,
    skills: &[TacticsSkillInput],
) -> TacticsRaidPlan {
    let reserve_ratio = if matches!(role, "healer" | "buffer") {
        0.35
    } else {
        0.15
    };
    let mut matched: Vec<(u32, bool)> = skills
        .iter()
        .filter(|s| {
            s.target_kind == "enemy"
                && s.skill_type == effect_skill_type
                && matches!(s.effect.as_str(), "root" | "sleep" | "stun" | "paralyze")
                && !matches!(s.source_target.as_str(), "aura" | "area" | "front_area")
                && (s.requires_item_kind != "shield" || has_shield)
        })
        .map(|s| (s.index, s.effect == "root"))
        .collect();
    matched.sort_by(|a, b| b.1.cmp(&a.1));
    TacticsRaidPlan {
        reserve_ratio,
        skill_indices: matched.into_iter().map(|(i, _)| i).collect(),
    }
}

pub fn tactics_sort_raid_adds(primary_target_id: Option<f64>, add_ids: &[f64]) -> Vec<u32> {
    let mut pairs: Vec<(u32, bool)> = add_ids
        .iter()
        .enumerate()
        .map(|(i, &id)| {
            let is_primary = primary_target_id.is_some_and(|p| p == id);
            (i as u32, is_primary)
        })
        .collect();
    pairs.sort_by(|a, b| a.1.cmp(&b.1));
    pairs.into_iter().map(|(i, _)| i).collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct TacticsNonRaidCcPlan {
    pub reserve_ratio: f64,
    pub preference_ids: Vec<i32>,
    pub reason: &'static str,
}

pub fn tactics_non_raid_cc_plan(
    role: &str,
    threats_len: u32,
    self_defense: bool,
    mp: f64,
    max_mp: f64,
) -> Option<TacticsNonRaidCcPlan> {
    if !matches!(role, "mage" | "healer" | "buffer") {
        return None;
    }
    let min_threats = if self_defense { 1 } else { 2 };
    if threats_len < min_threats {
        return None;
    }
    if !self_defense && tactics_ratio(mp, max_mp) < 0.45 {
        return None;
    }
    let preference_ids = match role {
        "mage" => vec![1069],
        "healer" => vec![1201, 1069],
        _ => vec![1201, 1069, 1097, 1208],
    };
    Some(TacticsNonRaidCcPlan {
        reserve_ratio: if self_defense { 0.0 } else { 0.35 },
        preference_ids,
        reason: if self_defense {
            "control_personal_attacker"
        } else {
            "control_party_add"
        },
    })
}

pub fn tactics_raid_debuff_plan(
    role: &str,
    effect_type: &str,
    cancel_type: &str,
    bane_type: &str,
    skills: &[TacticsSkillInput],
) -> TacticsRaidPlan {
    let reserve_ratio = if matches!(role, "healer" | "buffer") {
        0.35
    } else if role == "mage" {
        0.18
    } else {
        0.10
    };
    let skill_indices = skills
        .iter()
        .filter(|s| {
            if s.target_kind != "enemy" {
                return false;
            }
            let pure_debuff = s.skill_type == effect_type && s.effect_type == "debuff";
            if !pure_debuff && s.skill_type != cancel_type && s.skill_type != bane_type {
                return false;
            }
            if s.not_used_in_c4
                || matches!(s.source_target.as_str(), "aura" | "area" | "front_area")
            {
                return false;
            }
            let eff = s.effect.to_lowercase();
            !eff.contains("sleep")
                && !eff.contains("fear")
                && !eff.contains("root")
                && !eff.contains("stun")
                && !eff.contains("paralyze")
        })
        .map(|s| s.index)
        .collect();

    TacticsRaidPlan {
        reserve_ratio,
        skill_indices,
    }
}

// ===========================================================================
// 5. HotBotPolicyOverlay (`bot_policy_overlay_*`)
// ===========================================================================

pub const OVERLAY_DEFAULT_TTL_MS: f64 = 15.0 * 60.0 * 1000.0;
pub const OVERLAY_MIN_TTL_MS: f64 = 5.0 * 1000.0;
pub const OVERLAY_MAX_TTL_MS: f64 = 30.0 * 60.0 * 1000.0;
pub const OVERLAY_MAX_SKILL_PRIORITIES: usize = 12;
pub const OVERLAY_MAX_SKILL_WEIGHT: f64 = 50.0;
pub const OVERLAY_MAX_BUFF_POLICIES: usize = 24;
pub const OVERLAY_STANCES: [&str; 4] = ["balanced", "aggressive", "defensive", "ranged"];

pub fn overlay_ttl(value: f64) -> f64 {
    if !value.is_finite() {
        return OVERLAY_DEFAULT_TTL_MS;
    }
    clamp(value.floor(), OVERLAY_MIN_TTL_MS, OVERLAY_MAX_TTL_MS)
}

pub fn overlay_can_restore_pull(
    current_mode: Option<&str>,
    current_puller_id: f64,
    applied_mode: Option<&str>,
    applied_puller_id: f64,
) -> bool {
    let cur_mode = current_mode.filter(|s| !s.is_empty()).unwrap_or("auto");
    let app_mode = applied_mode.filter(|s| !s.is_empty()).unwrap_or("auto");
    let cur_id = if current_puller_id.is_nan() || current_puller_id == 0.0 {
        0.0
    } else {
        current_puller_id
    };
    let app_id = if applied_puller_id.is_nan() || applied_puller_id == 0.0 {
        0.0
    } else {
        applied_puller_id
    };
    cur_mode == app_mode && cur_id == app_id
}

#[derive(Debug, Clone, PartialEq)]
pub struct OverlayPriorityRaw {
    pub skill_id: f64,
    pub weight: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OverlayPriorityEntry {
    pub skill_id: String,
    pub weight: f64,
}

fn format_js_number(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 9_007_199_254_740_991.0 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

pub fn overlay_normalize_priorities(entries: &[OverlayPriorityRaw]) -> Vec<OverlayPriorityEntry> {
    let mut valid: Vec<(f64, f64)> = entries
        .iter()
        .map(|e| {
            let w = if e.weight.is_nan() || e.weight == 0.0 {
                0.0
            } else {
                clamp(e.weight, -OVERLAY_MAX_SKILL_WEIGHT, OVERLAY_MAX_SKILL_WEIGHT)
            };
            (e.skill_id, w)
        })
        .filter(|(id, w)| *id > 0.0 && *w != 0.0)
        .collect();

    valid.sort_by(|a, b| {
        f64_cmp_desc(a.1.abs(), b.1.abs()).then_with(|| f64_cmp_asc(a.0, b.0))
    });
    valid.truncate(OVERLAY_MAX_SKILL_PRIORITIES);
    valid
        .into_iter()
        .map(|(id, w)| OverlayPriorityEntry {
            skill_id: format_js_number(id),
            weight: w,
        })
        .collect()
}

pub fn overlay_normalize_stance(value: Option<&str>) -> Option<String> {
    let lower = value.unwrap_or("").to_lowercase();
    if OVERLAY_STANCES.contains(&lower.as_str()) {
        Some(lower)
    } else {
        None
    }
}

fn normalize_buff_list(values: Option<&[String]>) -> Vec<String> {
    let Some(list) = values else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for entry in list {
        let normalized = entry
            .trim()
            .to_lowercase()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join("_");
        if !normalized.is_empty() && seen.insert(normalized.clone()) {
            out.push(normalized);
            if out.len() >= OVERLAY_MAX_BUFF_POLICIES {
                break;
            }
        }
    }
    out
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OverlayBuffPolicy {
    pub excluded: Vec<String>,
    pub allowed: Vec<String>,
}

pub fn overlay_normalize_buff_policy(
    has_obj: bool,
    excluded: Option<&[String]>,
    allowed: Option<&[String]>,
) -> OverlayBuffPolicy {
    if !has_obj {
        return OverlayBuffPolicy::default();
    }
    OverlayBuffPolicy {
        excluded: normalize_buff_list(excluded),
        allowed: normalize_buff_list(allowed),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct OverlayPull {
    pub permission: Option<String>,
    pub mode: Option<String>,
    pub puller_id: Option<f64>,
}

pub fn overlay_normalize_pull(
    has_obj: bool,
    permission: Option<&str>,
    mode: Option<&str>,
    puller_id: f64,
) -> Option<OverlayPull> {
    if !has_obj {
        return None;
    }
    let perm = permission
        .filter(|&p| matches!(p, "allow" | "deny"))
        .map(str::to_string);
    let m = mode
        .filter(|&m| matches!(m, "auto" | "leader" | "bot" | "off"))
        .map(str::to_string);
    let pid = if puller_id.is_nan() || puller_id == 0.0 {
        None
    } else {
        Some(puller_id)
    };
    if perm.is_none() && m.is_none() && pid.is_none() {
        return None;
    }
    Some(OverlayPull {
        permission: perm,
        mode: m,
        puller_id: pid,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct OverlayMergeInput {
    pub now: f64,
    pub raw_reason: String,
    pub previous_created_at: f64,
    pub requested_ttl_ms: f64,
    pub skill_priorities: Vec<OverlayPriorityRaw>,
    pub clear_skill_priorities: bool,
    pub combat_stance: Option<String>,
    pub clear_combat_stance: bool,
    pub has_buff_policy: bool,
    pub buff_excluded: Option<Vec<String>>,
    pub buff_allowed: Option<Vec<String>>,
    pub clear_buff_policy: bool,
    pub has_pull: bool,
    pub pull_permission: Option<String>,
    pub pull_mode: Option<String>,
    pub puller_id: f64,
    pub clear_pull: bool,
    pub has_patch_pull: bool,
    pub prev_pull_applied_mode: Option<String>,
    pub prev_pull_applied_puller_id: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OverlayPullApplied {
    pub mode: String,
    pub puller_id: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OverlayMerged {
    pub reason: String,
    pub created_at: f64,
    pub updated_at: f64,
    pub expires_at: f64,
    pub skill_priorities: Vec<OverlayPriorityEntry>,
    pub combat_stance: Option<String>,
    pub buff_policy: OverlayBuffPolicy,
    pub pull: Option<OverlayPull>,
    pub pull_applied: Option<OverlayPullApplied>,
}

pub fn overlay_merge(input: &OverlayMergeInput) -> OverlayMerged {
    let reason: String = input.raw_reason.encode_utf16().take(160).collect::<Vec<u16>>()
        .pipe_utf16_lossy();
    let created_at = if input.previous_created_at.is_nan() || input.previous_created_at == 0.0 {
        input.now
    } else {
        input.previous_created_at
    };
    let expires_at = input.now + overlay_ttl(input.requested_ttl_ms);

    let skill_priorities = if input.clear_skill_priorities {
        Vec::new()
    } else {
        overlay_normalize_priorities(&input.skill_priorities)
    };
    let combat_stance = if input.clear_combat_stance {
        None
    } else {
        overlay_normalize_stance(input.combat_stance.as_deref())
    };
    let buff_policy = if input.clear_buff_policy {
        OverlayBuffPolicy::default()
    } else {
        overlay_normalize_buff_policy(
            input.has_buff_policy,
            input.buff_excluded.as_deref(),
            input.buff_allowed.as_deref(),
        )
    };
    let mut pull = overlay_normalize_pull(
        input.has_pull,
        input.pull_permission.as_deref(),
        input.pull_mode.as_deref(),
        input.puller_id,
    );
    let pull_applied = if input.has_patch_pull {
        pull.as_ref().map(|p| OverlayPullApplied {
            mode: p.mode.clone().unwrap_or_else(|| "auto".to_string()),
            puller_id: p.puller_id,
        })
    } else if let Some(ref prev_mode) = input.prev_pull_applied_mode {
        Some(OverlayPullApplied {
            mode: prev_mode.clone(),
            puller_id: input.prev_pull_applied_puller_id,
        })
    } else {
        None
    };
    if input.clear_pull {
        pull = None;
    }

    OverlayMerged {
        reason,
        created_at,
        updated_at: input.now,
        expires_at,
        skill_priorities,
        combat_stance,
        buff_policy,
        pull,
        pull_applied,
    }
}

trait PipeUtf16Lossy {
    fn pipe_utf16_lossy(self) -> String;
}

impl PipeUtf16Lossy for Vec<u16> {
    fn pipe_utf16_lossy(self) -> String {
        String::from_utf16_lossy(&self)
    }
}

pub fn overlay_expires_in_sec(expires_at: f64, now: f64) -> f64 {
    let sec = ((expires_at - now) / 1000.0).ceil();
    if sec.is_nan() || sec <= 0.0 {
        0.0
    } else {
        sec
    }
}

// ===========================================================================
// 6. PersonalGearProgression (`bot_personal_gear_*`)
// ===========================================================================

pub const GEAR_PREPARED_LEVEL: i32 = 40;
pub const GEAR_RANKS: [&str; 6] = ["none", "d", "c", "b", "a", "s"];

#[inline]
pub fn gear_rank_index(rank: Option<&str>) -> i32 {
    let r = rank.unwrap_or("none");
    GEAR_RANKS
        .iter()
        .position(|&x| x == r)
        .map(|i| i as i32)
        .unwrap_or(-1)
}

#[inline]
pub fn gear_is_weapon_slot(slot: i32) -> bool {
    slot == 7 || slot == 14
}

#[inline]
pub fn gear_slot_priority(slot: i32) -> i32 {
    match slot {
        7 | 14 => 3,
        6 | 8 | 9 | 10 | 11 | 12 | 15 => 2,
        1..=5 => 1,
        _ => 0,
    }
}

pub fn personal_gear_is_adventurer(
    has_craft_station_id: bool,
    activity: Option<&str>,
    has_craft_shop: bool,
    generated_index: f64,
) -> bool {
    !has_craft_station_id
        && !(activity == Some("crafting") && has_craft_shop && generated_index >= 10000.0)
}

pub fn personal_gear_is_c_grade_helmet(rank: Option<&str>, slot: f64) -> bool {
    rank == Some("c") && slot == 6.0
}

pub fn personal_gear_is_market_only_tier(slot: f64, rank: Option<&str>) -> bool {
    slot > 0.0 && gear_rank_index(rank) >= 4
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PersonalGearBaselineParams {
    pub level: f64,
    pub baseline_level: i32,
    pub rank: i32,
}

pub fn personal_gear_baseline_params(
    raw_level: f64,
    minimum_rank: Option<i32>,
) -> PersonalGearBaselineParams {
    let level = if raw_level.is_nan() || raw_level <= 1.0 {
        1.0
    } else {
        raw_level
    };
    let baseline_level = if minimum_rank == Some(3) {
        52
    } else if level < 20.0 {
        10
    } else if level < 40.0 {
        20
    } else {
        40
    };
    let rank = minimum_rank.unwrap_or(if level >= 40.0 {
        2
    } else if level >= 20.0 {
        1
    } else {
        0
    });
    PersonalGearBaselineParams {
        level,
        baseline_level,
        rank,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PersonalGearSlotInput {
    pub slot: i32,
    pub empty: bool,
    pub current_rank: Option<String>,
    pub current_starter: bool,
    pub current_score: f64,
    pub min_score: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PersonalGearGap {
    pub slot: i32,
    pub rank: i32,
    pub min_score: f64,
    pub priority: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PersonalGearGapResult {
    pub required: bool,
    pub gaps: Vec<PersonalGearGap>,
}

pub fn personal_gear_evaluate_gaps(
    level: f64,
    rank: i32,
    two_handed: bool,
    entries: &[PersonalGearSlotInput],
) -> PersonalGearGapResult {
    let mut gaps = Vec::new();
    for entry in entries {
        let slot = entry.slot;
        if slot == 8 && two_handed {
            continue;
        }
        let weapon = gear_is_weapon_slot(slot);
        let cur_rank_idx = gear_rank_index(entry.current_rank.as_deref());
        let missed_weapon_grade = level >= 20.0 && weapon && (entry.empty || cur_rank_idx < 1);
        let required_rank = if missed_weapon_grade { 1 } else { rank };
        let inadequate = !entry.empty
            && (cur_rank_idx < required_rank
                || (level < 20.0
                    && (entry.current_starter || entry.current_score < entry.min_score)));
        let priority = if level >= 40.0 && slot == 6 {
            0
        } else if missed_weapon_grade {
            3
        } else if level >= 40.0 {
            gear_slot_priority(slot)
        } else if entry.empty {
            if weapon {
                3
            } else {
                2
            }
        } else {
            1
        };
        if entry.empty || inadequate {
            gaps.push(PersonalGearGap {
                slot,
                rank: required_rank,
                min_score: entry.min_score,
                priority,
            });
        }
    }
    let required = gaps.iter().any(|g| g.priority > 0);
    PersonalGearGapResult { required, gaps }
}

pub fn personal_gear_needs_b_grade_reassess(required: bool, level: f64) -> bool {
    !required && !(level < 52.0)
}

pub fn personal_gear_acquisition_rank(
    level_rank: &str,
    assessment_required: bool,
    assessment_rank: Option<i32>,
) -> String {
    let rank_idx = gear_rank_index(Some(level_rank));
    let cap_rank = assessment_rank.filter(|&r| r != 0).unwrap_or(2);
    if assessment_required && rank_idx > cap_rank {
        GEAR_RANKS
            .get(cap_rank.max(0) as usize)
            .copied()
            .unwrap_or(level_rank)
            .to_string()
    } else {
        level_rank.to_string()
    }
}

pub fn personal_gear_gap_slot_lookup(slot: f64, gap_slots: &[i32]) -> Option<i32> {
    let slot_i32 = if slot.is_finite() {
        slot as i32
    } else {
        return None;
    };
    if gap_slots.contains(&slot_i32) {
        return Some(slot_i32);
    }
    if gear_slot_priority(slot_i32) == 3 {
        if gap_slots.contains(&7) {
            return Some(7);
        }
        if gap_slots.contains(&14) {
            return Some(14);
        }
    } else if slot_i32 == 15 {
        if gap_slots.contains(&10) {
            return Some(10);
        }
        if gap_slots.contains(&11) {
            return Some(11);
        }
    } else if slot_i32 == 10 || slot_i32 == 11 {
        if gap_slots.contains(&15) {
            return Some(15);
        }
    }
    None
}

pub fn personal_gear_eval_priority(
    item_rank: Option<&str>,
    is_starter: bool,
    item_score: f64,
    gap_rank: i32,
    gap_min_score: f64,
    gap_priority: i32,
) -> i32 {
    if gear_rank_index(item_rank) < gap_rank {
        return 0;
    }
    if gap_rank == 0 && (is_starter || item_score < gap_min_score) {
        return 0;
    }
    gap_priority
}

pub fn personal_gear_prep_eligible(is_personal: bool, level: f64) -> bool {
    is_personal && !(level < 20.0 || level >= GEAR_PREPARED_LEVEL as f64)
}

pub fn personal_gear_allows_c_grade(is_adventurer: bool, level: f64, is_personal: bool) -> bool {
    is_adventurer && (level >= 40.0 || is_personal)
}

// ===========================================================================
// Unit Tests
// ===========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hot_lod_tier_hysteresis_and_nan() {
        let base = HotLodEvaluateInput {
            combat: false,
            autopilot_permissions: false,
            promoted_until: 0.0,
            last_promotion_reason: None,
            prev_tier: "preload".to_string(),
            nearest_distance: 3500.0,
            client_visibility_radius: 6000.0,
            keep_hot_radius: 8000.0,
            has_real_players: true,
            now: 10000.0,
        };
        let r1 = hot_lod_evaluate_tier(&base);
        assert_eq!(r1.tier, "full");
        assert_eq!(r1.reason, "near_player");
        assert_eq!(r1.rounded_distance, Some(3500.0));

        // Hysteresis stays full up to 4000 when previous tier was full.
        let r2 = hot_lod_evaluate_tier(&HotLodEvaluateInput {
            prev_tier: "full".to_string(),
            nearest_distance: 3900.0,
            ..base.clone()
        });
        assert_eq!(r2.tier, "full");
        assert_eq!(r2.reason, "distance_hysteresis");

        // Past 4000 falls to visible.
        let r3 = hot_lod_evaluate_tier(&HotLodEvaluateInput {
            prev_tier: "full".to_string(),
            nearest_distance: 4001.0,
            ..base.clone()
        });
        assert_eq!(r3.tier, "visible");
        assert_eq!(r3.reason, "far_visible");
        assert!(r3.player_visible);

        // Out of view but inside keepHotRadius.
        let r4 = hot_lod_evaluate_tier(&HotLodEvaluateInput {
            nearest_distance: 6400.0,
            ..base.clone()
        });
        assert_eq!(r4.tier, "visible");
        assert_eq!(r4.reason, "out_of_view");
        assert!(!r4.player_visible);

        // NaN distance must fail closed to preload (never full/visible).
        let r_nan = hot_lod_evaluate_tier(&HotLodEvaluateInput {
            nearest_distance: f64::NAN,
            ..base.clone()
        });
        assert_eq!(r_nan.tier, "preload");
        assert_eq!(r_nan.rounded_distance, None);
        assert!(!r_nan.player_visible);
    }

    #[test]
    fn test_hot_lod_stats_and_telemetry() {
        let s = hot_lod_stats(&[10.4, 2.4, 100.6, f64::NAN]);
        // NaN sorts last, but normal inputs sort cleanly without panic.
        assert_eq!(s.count, 4);
        assert_eq!(hot_lod_stats(&[]).count, 0);

        let clean = hot_lod_stats(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0]);
        assert_eq!(clean.count, 10);
        assert_eq!(clean.avg_ms, 6.0);
        assert_eq!(clean.p95_ms, 10.0);
        assert_eq!(clean.max_ms, 10.0);

        let mut tel = HotLodTelemetry::new();
        for i in 0..70 {
            tel.record_subsystem(&format!("sub_{i}"), 1.0, 1.0);
        }
        tel.record_packet_broadcast(0.0, 100.0);
        tel.record_packet_broadcast(3.0, 50.0);
        let (counters, delta, _tick, _status, subs) = tel.snapshot();
        assert_eq!(counters.packet_skips, 1.0);
        assert_eq!(counters.packet_broadcasts, 1.0);
        assert_eq!(counters.packet_recipients, 3.0);
        assert_eq!(counters.packet_bytes, 150.0);
        assert_eq!(delta.packet_bytes, 150.0);
        assert_eq!(subs.len(), DIAGNOSTIC_KEY_LIMIT);
        assert_eq!(subs.last().unwrap().0, "other");
        assert_eq!(subs.last().unwrap().1.items, 7.0);
    }

    #[test]
    fn test_hot_lod_subsystem_insertion_order_and_promote_reason() {
        let mut tel = HotLodTelemetry::new();
        tel.record_subsystem("zebra", 1.0, 1.0);
        tel.record_subsystem("alpha", 2.0, 1.0);
        tel.record_subsystem("zebra", 3.0, 2.0);
        tel.record_subsystem("middle", 4.0, 1.0);
        let (_, _, _, _, subs) = tel.snapshot();
        let names: Vec<&str> = subs.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(names, vec!["zebra", "alpha", "middle"]);

        let p_null = hot_lod_promote_state(0.0, None, None, 1000.0);
        assert_eq!(p_null.promoted_until, 1000.0 + LOD_PROMOTION_HOLD_MS);
        assert!(p_null.count_increment);
        let p_same_null = hot_lod_promote_state(9000.0, None, None, 1000.0);
        assert!(!p_same_null.count_increment);
        let p_str = hot_lod_promote_state(9000.0, Some("a"), Some("b"), 1000.0);
        assert!(p_str.count_increment);
    }

    #[test]
    fn test_revenge_rules() {
        assert!(revenge_still_wanted("revenge", 0.5, 0.2, false));
        assert!(!revenge_still_wanted("revenge", 0.5, f64::NAN, false));
        assert!(!revenge_still_wanted("clan_war", 0.0, 0.0, true));

        let pre = revenge_allows_precheck(true, true, 2000.0, 1000.0, true, 500.0, 1500.0, "revenge");
        assert_eq!(pre, "check_participation");
        assert_eq!(
            revenge_allows_precheck(true, true, 1000.0, 1000.0, true, 500.0, 1500.0, "revenge"),
            "false"
        );
        assert_eq!(
            revenge_allows_precheck(true, true, 2000.0, 1000.0, true, f64::NAN, 1500.0, "revenge"),
            "false"
        );
        assert!(revenge_allows_continued(
            2000.0,
            1000.0,
            "party_attack",
            false,
            1.0,
            2.0,
            &[vec![1.0, 3.0], vec![2.0]],
            Some("initiator")
        ));
        assert_eq!(revenge_sanitize_name("Foo\x00\x1fBar"), "FooBar");
        // UTF-16 24-code-unit truncation (matching JS String.prototype.slice(0, 24)).
        let emojis = "😀".repeat(15); // 15 * 2 = 30 UTF-16 units
        let sanitized_emojis = revenge_sanitize_name(&emojis);
        assert_eq!(sanitized_emojis.encode_utf16().count(), 24);
        assert_eq!(sanitized_emojis.chars().count(), 12);
        // 23 ASCII chars + 1 supplementary emoji (2 UTF-16 units) -> stops before exceeding 24.
        let boundary = format!("{}😀", "a".repeat(23));
        let sanitized_boundary = revenge_sanitize_name(&boundary);
        assert_eq!(sanitized_boundary.encode_utf16().count(), 23);
        assert_eq!(revenge_meet_gate(true, true, f64::NAN, 900.0, "revenge", false), Some("too_far"));
        assert_eq!(
            revenge_player_seen_gate(true, true, false, false, false, Some(1.0), 2.0, false, 0),
            "skip"
        );
        assert_eq!(
            revenge_player_seen_gate(true, true, true, false, false, Some(1.0), 2.0, false, 32),
            "reset_and_add"
        );
        assert_eq!(
            revenge_player_seen_gate(true, true, true, false, false, Some(2.0), 2.0, false, 32),
            "capped"
        );
    }

    #[test]
    fn test_availability_rules() {
        assert_eq!(avail_social_refusal(-6.0, 0.0), Some("relationship_hostile"));
        assert_eq!(avail_social_refusal(-5.0, 9.0), None);
        assert_eq!(avail_social_refusal(0.0, 10.0), Some("relationship_hostile"));
        assert_eq!(avail_catalog_key(42.0, "Bob"), "id:42");
        assert_eq!(avail_catalog_key(0.0, "  Bob  "), "name:bob");

        let decision = avail_decide_reason(&AvailDecideInput {
            static_service: false,
            const_party: false,
            const_party_current: false,
            clan_leader: false,
            already_grouped: false,
            relationship_reason: None,
            memory_trust: 0.0,
            memory_hostility: 0.0,
            bot_level: 73.0,
            player_level: 60.0,
        });
        assert!(!decision.available);
        assert_eq!(decision.reason, "level_gap_too_large");

        let ranked = avail_rank_list(&[
            AvailRankEntry { index: 0, available: false, distance: Some(10.0) },
            AvailRankEntry { index: 1, available: true, distance: Some(500.0) },
            AvailRankEntry { index: 2, available: true, distance: Some(100.0) },
        ]);
        assert_eq!(ranked, vec![2, 1, 0]);
    }

    #[test]
    fn test_party_class_tactics() {
        assert_eq!(tactics_lineage_class_id(113.0), 46.0);
        assert_eq!(tactics_lineage_class_id(45.0), 45.0);
        assert!(tactics_has_equipped_shield(&["Armor.Chest".into(), "Armor.Shield".into()]));

        // Titan at 25% HP with 2 mobs gets Battle Roar then Guts.
        let cands = tactics_self_action_candidates("dps", 113.0, 25.0, 100.0, 2, false, false, true);
        assert_eq!(cands.len(), 2);
        assert_eq!(cands[0].skill_id, 121);
        assert_eq!(cands[1].skill_id, 139);

        // Titan at 25% HP with 1 mob gets Battle Roar then Frenzy.
        let cands1 = tactics_self_action_candidates("dps", 113.0, 25.0, 100.0, 1, false, false, true);
        assert_eq!(cands1[1].skill_id, 176);

        // Tank with UD unanchored gets no UD.
        let tank_unanchored = tactics_self_action_candidates("tank", 5.0, 30.0, 100.0, 2, true, true, false);
        assert_eq!(tank_unanchored.len(), 1);
        assert_eq!(tank_unanchored[0].skill_id, 82);

        let adds = tactics_sort_raid_adds(Some(10.0), &[10.0, 20.0, 30.0]);
        assert_eq!(adds, vec![1, 2, 0]);

        assert_eq!(tactics_pick_nearest(0.0, 0.0, &[
            TacticsPoint { index: 0, x: f64::NAN, y: 0.0 },
            TacticsPoint { index: 1, x: 50.0, y: 0.0 },
        ]), Some(1));
    }

    #[test]
    fn test_policy_overlay() {
        assert_eq!(overlay_ttl(f64::NAN), OVERLAY_DEFAULT_TTL_MS);
        assert_eq!(overlay_ttl(1000.0), OVERLAY_MIN_TTL_MS);
        assert_eq!(overlay_ttl(9_999_999.0), OVERLAY_MAX_TTL_MS);

        let prios = overlay_normalize_priorities(&[
            OverlayPriorityRaw { skill_id: 10.0, weight: 5.0 },
            OverlayPriorityRaw { skill_id: 20.0, weight: -99.0 },
            OverlayPriorityRaw { skill_id: 0.0, weight: 30.0 },
            OverlayPriorityRaw { skill_id: 30.0, weight: 0.0 },
        ]);
        assert_eq!(prios.len(), 2);
        assert_eq!(prios[0].skill_id, "20");
        assert_eq!(prios[0].weight, -50.0);
        assert_eq!(prios[1].skill_id, "10");

        let buffs = overlay_normalize_buff_policy(
            true,
            Some(&["  Greater   Might ".into(), "greater might".into(), "".into()]),
            None,
        );
        assert_eq!(buffs.excluded, vec!["greater_might"]);
        assert!(buffs.allowed.is_empty());

        assert_eq!(overlay_normalize_stance(Some("RANGED")), Some("ranged".into()));
        assert_eq!(overlay_normalize_stance(Some("unknown")), None);
        assert!(overlay_can_restore_pull(None, 0.0, Some("auto"), f64::NAN));
    }

    #[test]
    fn test_personal_gear_progression() {
        assert!(personal_gear_is_adventurer(false, Some("hunting"), false, 0.0));
        assert!(!personal_gear_is_adventurer(true, Some("hunting"), false, 0.0));
        assert!(!personal_gear_is_adventurer(false, Some("crafting"), true, 10000.0));
        assert!(personal_gear_is_c_grade_helmet(Some("c"), 6.0));
        assert!(!personal_gear_is_c_grade_helmet(Some("b"), 6.0));

        // Level 40 missing C helmet only -> gaps has slot 6 with priority 0, required == false.
        let res = personal_gear_evaluate_gaps(
            40.0,
            2,
            false,
            &[PersonalGearSlotInput {
                slot: 6,
                empty: true,
                current_rank: None,
                current_starter: false,
                current_score: 0.0,
                min_score: 0.0,
            }],
        );
        assert!(!res.required);
        assert_eq!(res.gaps.len(), 1);
        assert_eq!(res.gaps[0].priority, 0);

        // Level 45 with NG weapon -> missed_weapon_grade -> rank 1, priority 3, required == true.
        let res_wpn = personal_gear_evaluate_gaps(
            45.0,
            2,
            false,
            &[PersonalGearSlotInput {
                slot: 14,
                empty: false,
                current_rank: Some("none".into()),
                current_starter: false,
                current_score: 10.0,
                min_score: 0.0,
            }],
        );
        assert!(res_wpn.required);
        assert_eq!(res_wpn.gaps[0].rank, 1);
        assert_eq!(res_wpn.gaps[0].priority, 3);

        assert_eq!(personal_gear_gap_slot_lookup(7.0, &[14]), Some(14));
        assert_eq!(personal_gear_gap_slot_lookup(15.0, &[10, 11]), Some(10));
        assert_eq!(personal_gear_gap_slot_lookup(11.0, &[15]), Some(15));
        assert!(!personal_gear_prep_eligible(true, 19.0));
        assert!(personal_gear_prep_eligible(true, 25.0));
        assert!(!personal_gear_prep_eligible(true, 40.0));
    }
}
