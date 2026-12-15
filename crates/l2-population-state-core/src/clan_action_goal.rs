#![forbid(unsafe_code)]
//! Pure-safe domain kernels for `ClanActionService` and `ClanTitleService`.
//!
//! Zero external dependencies, zero `napi` dependencies, zero global mutable state.

use std::collections::{HashMap, HashSet};

use crate::{f64_cmp_asc, finite_or, js_max, js_min};

pub const MAX_HISTORY_EVENTS: usize = 5;
pub const TITLE_BATCH_SIZE: usize = 8;

pub const ACTION_PLAN: &str = "goal_plan";
pub const ACTION_CONTRIBUTION: &str = "contribution";
pub const ACTION_WAREHOUSE: &str = "warehouse";
pub const ACTION_MARKET: &str = "market";
pub const ACTION_PARTY: &str = "party";
pub const ACTION_TITLES: &str = "member_titles";
pub const ACTION_SUPPLIES: &str = "supplies";
pub const ACTION_PRODUCTION: &str = "production";

/// Canonical `u64` hash key matching JS SameValueZero (`-0.0 == +0.0`, canonical `NaN`).
#[inline]
fn f64_key(v: f64) -> u64 {
    if v == 0.0 {
        0.0_f64.to_bits()
    } else if v.is_nan() {
        f64::NAN.to_bits()
    } else {
        v.to_bits()
    }
}

/// Formats an `f64` similarly to JS `String(n)` for integers and finite floats (`-0.0` -> `"0"`).
fn js_num_str(v: f64) -> String {
    if v.is_nan() {
        return "NaN".to_string();
    }
    if v.is_infinite() {
        return if v.is_sign_positive() {
            "Infinity".to_string()
        } else {
            "-Infinity".to_string()
        };
    }
    if v == 0.0 {
        return "0".to_string();
    }
    if v.fract() == 0.0 && v.abs() <= 9_007_199_254_740_991.0 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

#[inline]
fn js_round_pos(v: f64) -> f64 {
    if !v.is_finite() {
        return v;
    }
    (v + 0.5).floor()
}

#[inline]
fn is_js_ws(c: char) -> bool {
    c.is_whitespace() || c == '\u{FEFF}'
}

// ===========================================================================
// ClanTitleService Kernels
// ===========================================================================

/// Mirrors JS `String(value || '').trim().replace(/\s+/g, ' ')`.
pub fn clean_title(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut prev_ws = true;
    for c in value.chars() {
        if is_js_ws(c) {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            out.push(c);
            prev_ws = false;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

/// Exact match for JS `TITLE_PATTERN = /^[A-Za-z0-9][A-Za-z0-9 '&+.,:!?-]{1,31}$/`.
pub fn is_valid_title(title: &str) -> bool {
    let bytes = title.as_bytes();
    if bytes.len() < 2 || bytes.len() > 32 {
        return false;
    }
    if !bytes[0].is_ascii_alphanumeric() {
        return false;
    }
    bytes[1..].iter().all(|&b| {
        b.is_ascii_alphanumeric()
            || matches!(
                b,
                b' ' | b'\'' | b'&' | b'+' | b'.' | b',' | b':' | b'!' | b'?' | b'-'
            )
    })
}

#[derive(Debug, Clone)]
pub struct TitleHistoryInput {
    pub event_type: String,
    pub goal_type: String,
    pub plan: String,
    pub reason_code: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TitleHistoryEntry {
    pub event: String,
    pub goal: String,
    pub route: String,
    pub reason: String,
}

pub fn compact_history(events: &[TitleHistoryInput]) -> Vec<TitleHistoryEntry> {
    events
        .iter()
        .take(MAX_HISTORY_EVENTS)
        .map(|e| TitleHistoryEntry {
            event: e.event_type.clone(),
            goal: e.goal_type.clone(),
            route: e.plan.clone(),
            reason: e.reason_code.clone(),
        })
        .collect()
}

#[derive(Debug, Clone)]
pub struct TitleGoalInput {
    pub goal_type: String,
    pub status: String,
    pub route: String,
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TitleCompactGoal {
    pub goal_type: String,
    pub status: String,
    pub route: String,
    pub target: String,
}

#[derive(Debug, Clone)]
pub struct TitleMemberInput {
    pub character_id: f64,
    pub name: String,
    pub title: String,
    pub level: f64,
    pub class_id: Option<f64>,
    pub class_name: Option<String>,
    pub role: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TitleMemberOut {
    pub character_id: f64,
    pub name: String,
    pub title: String,
    pub leader: bool,
    pub level: f64,
    pub class_id: Option<f64>,
    pub class_name: Option<String>,
    pub role: String,
}

#[derive(Debug, Clone)]
pub struct TitleSnapshotInput {
    pub clan_id: f64,
    pub clan_name: String,
    pub clan_level: f64,
    pub leader_id: f64,
    pub current_goal: Option<TitleGoalInput>,
    pub members: Vec<TitleMemberInput>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TitleSnapshotOut {
    pub key: String,
    pub missing_member_ids: Vec<f64>,
    pub has_more_titles: bool,
    pub clan_name: String,
    pub clan_level: f64,
    pub member_count: u32,
    pub current_goal: Option<TitleCompactGoal>,
    pub members: Vec<TitleMemberOut>,
}

pub fn build_title_snapshot(input: &TitleSnapshotInput) -> TitleSnapshotOut {
    let clan_id = finite_or(input.clan_id, 0.0);
    let clan_level = finite_or(input.clan_level, 0.0);
    let leader_id = finite_or(input.leader_id, 0.0);

    let mut members: Vec<TitleMemberOut> = input
        .members
        .iter()
        .filter_map(|m| {
            let cid = finite_or(m.character_id, 0.0);
            if cid <= 0.0 {
                return None;
            }
            Some(TitleMemberOut {
                character_id: cid,
                name: m.name.clone(),
                title: clean_title(&m.title),
                leader: cid == leader_id,
                level: finite_or(m.level, 0.0),
                class_id: m.class_id,
                class_name: m.class_name.clone(),
                role: m.role.clone(),
            })
        })
        .collect();

    members.sort_by(|left, right| {
        right
            .leader
            .cmp(&left.leader)
            .then_with(|| f64_cmp_asc(left.character_id, right.character_id))
    });

    let untitled_ids: Vec<f64> = members
        .iter()
        .filter(|m| m.title.is_empty())
        .map(|m| m.character_id)
        .collect();

    let missing_member_ids: Vec<f64> = untitled_ids.iter().take(TITLE_BATCH_SIZE).copied().collect();
    let has_more_titles = untitled_ids.len() > missing_member_ids.len();
    let joined_ids: Vec<String> = missing_member_ids.iter().map(|&id| js_num_str(id)).collect();
    let key = format!("clan:{}:titles:v1:{}", js_num_str(clan_id), joined_ids.join(","));

    let current_goal = input.current_goal.as_ref().map(|g| TitleCompactGoal {
        goal_type: g.goal_type.clone(),
        status: g.status.clone(),
        route: g.route.clone(),
        target: g.target.clone(),
    });

    let member_count = members.len() as u32;
    TitleSnapshotOut {
        key,
        missing_member_ids,
        has_more_titles,
        clan_name: input.clan_name.clone(),
        clan_level,
        member_count,
        current_goal,
        members,
    }
}

#[derive(Debug, Clone)]
pub struct TitleAssignmentInput {
    pub character_id: f64,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TitleAssignmentOut {
    pub character_id: f64,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TitleValidationOut {
    pub ok: bool,
    pub code: Option<String>,
    pub assignments: Option<Vec<TitleAssignmentOut>>,
}

pub fn validate_title_assignments(
    expected_ids: &[f64],
    existing_member_titles: &[String],
    has_assignments_array: bool,
    assignments: &[TitleAssignmentInput],
) -> TitleValidationOut {
    let invalid = || TitleValidationOut {
        ok: false,
        code: Some("invalid_clan_titles".to_string()),
        assignments: None,
    };

    if !has_assignments_array || assignments.len() != expected_ids.len() {
        return invalid();
    }

    let expected_set: HashSet<u64> = expected_ids.iter().map(|&id| f64_key(id)).collect();
    let mut seen_ids: HashSet<u64> = HashSet::with_capacity(expected_ids.len());
    let mut seen_titles: HashSet<String> = existing_member_titles
        .iter()
        .map(|t| clean_title(t).to_lowercase())
        .filter(|t| !t.is_empty())
        .collect();

    let mut normalized = Vec::with_capacity(assignments.len());
    for assignment in assignments {
        let character_id = finite_or(assignment.character_id, 0.0);
        let id_key = f64_key(character_id);
        let title = clean_title(&assignment.title);
        let title_key = title.to_lowercase();
        if !expected_set.contains(&id_key)
            || seen_ids.contains(&id_key)
            || !is_valid_title(&title)
            || seen_titles.contains(&title_key)
        {
            return invalid();
        }
        seen_ids.insert(id_key);
        seen_titles.insert(title_key);
        normalized.push(TitleAssignmentOut {
            character_id,
            title,
        });
    }

    if seen_ids.len() != expected_set.len() {
        return invalid();
    }

    TitleValidationOut {
        ok: true,
        code: None,
        assignments: Some(normalized),
    }
}

// ===========================================================================
// ClanActionService Kernels
// ===========================================================================

#[derive(Debug, Clone, Default)]
pub struct ActionResultInput {
    pub ok: bool,
    pub changed: bool,
    pub purchased: bool,
    pub started: bool,
    pub resolved: bool,
    pub succeeded: bool,
    pub pending: bool,
    pub retryable: bool,
    pub skipped: bool,
    pub warehouse_pending: bool,
    pub advanced_ok: bool,
    pub has_production: bool,
    pub deposited: f64,
    pub exchanged: f64,
    pub warehouse_deposited: f64,
    pub code: String,
    pub reason: String,
}

impl ActionResultInput {
    fn reason_str(&self) -> &str {
        if !self.code.is_empty() {
            &self.code
        } else {
            &self.reason
        }
    }

    fn reason_or_code_market(&self) -> &str {
        if !self.reason.is_empty() {
            &self.reason
        } else {
            &self.code
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ActionDelayConfig {
    pub action_retry_ms: f64,
    pub equipment_review_ms: f64,
    pub goal_review_ms: f64,
}

pub fn cash_level_goal(
    clan_level: f64,
    clan_mode: &str,
    goal_type: &str,
    goal_controlled_by: &str,
    goal_target_level: f64,
) -> bool {
    clan_mode == "autonomous"
        && (clan_level == 0.0 || clan_level == 1.0)
        && goal_type == "level"
        && goal_controlled_by != "player"
        && goal_target_level == clan_level + 1.0
}

#[allow(clippy::too_many_arguments)]
pub fn action_type_for(
    has_clan: bool,
    has_goal: bool,
    clan_level_raw: f64,
    clan_mode: &str,
    goal_type: &str,
    goal_status: &str,
    goal_controlled_by: &str,
    goal_target_level_raw: f64,
    goal_plan_kind: &str,
    player_action_type: Option<&str>,
) -> Option<String> {
    if !has_clan || !has_goal {
        return None;
    }
    let cash_goal = cash_level_goal(
        clan_level_raw,
        clan_mode,
        goal_type,
        goal_controlled_by,
        goal_target_level_raw,
    );
    if goal_status == "completed" && !cash_goal {
        return None;
    }
    if goal_controlled_by == "player" {
        return player_action_type.map(str::to_owned);
    }
    let clan_level = finite_or(clan_level_raw, 0.0);
    if goal_plan_kind == "alliance_trial" && clan_level == 3.0 && clan_mode == "autonomous" {
        return Some(ACTION_CONTRIBUTION.to_string());
    }
    if goal_type == "equipment" || goal_type == "strategy" {
        return Some(ACTION_PLAN.to_string());
    }
    if clan_level <= 1.0 {
        return Some(ACTION_CONTRIBUTION.to_string());
    }
    match goal_plan_kind {
        "warehouse" => Some(ACTION_WAREHOUSE.to_string()),
        "market" => Some(ACTION_MARKET.to_string()),
        "farm" => Some(ACTION_PARTY.to_string()),
        _ => Some(ACTION_PLAN.to_string()),
    }
}

pub fn work_done(action_type: &str, result: &ActionResultInput) -> bool {
    match action_type {
        ACTION_CONTRIBUTION => {
            result.advanced_ok || finite_or(result.warehouse_deposited, 0.0) > 0.0
        }
        ACTION_WAREHOUSE => {
            finite_or(result.deposited, 0.0) > 0.0 || finite_or(result.exchanged, 0.0) > 0.0
        }
        ACTION_MARKET => result.purchased || result.advanced_ok,
        ACTION_PARTY => result.started || result.resolved || result.succeeded,
        _ => result.changed,
    }
}

pub fn review_delay_for(
    action_type: &str,
    goal_type: &str,
    result: &ActionResultInput,
    ok: bool,
    productive: Option<bool>,
    cfg: &ActionDelayConfig,
) -> f64 {
    if !ok {
        return cfg.action_retry_ms;
    }
    if action_type == ACTION_PLAN && goal_type == "equipment" {
        return cfg.equipment_review_ms;
    }
    let is_productive = productive.unwrap_or_else(|| work_done(action_type, result));
    if is_productive {
        return 0.0;
    }
    if action_type == ACTION_PLAN {
        return cfg.goal_review_ms;
    }
    cfg.action_retry_ms
}

pub fn deferred_retry_delay(
    action_type: &str,
    result: &ActionResultInput,
    party_not_ready_code: &str,
    cfg: &ActionDelayConfig,
) -> Option<f64> {
    let reason = result.reason_str();
    if matches!(action_type, ACTION_SUPPLIES | ACTION_WAREHOUSE) && result.warehouse_pending {
        return Some(cfg.action_retry_ms);
    }
    if matches!(action_type, ACTION_PLAN | ACTION_PRODUCTION)
        && result.retryable
        && reason == "clan_planning_deferred"
    {
        return Some(js_min(5000.0, cfg.action_retry_ms));
    }
    if action_type == ACTION_PLAN && result.pending && reason == "clan_llm_pending" {
        return Some(js_min(1000.0, cfg.action_retry_ms));
    }
    if action_type == ACTION_TITLES && result.pending {
        return Some(js_min(1000.0, cfg.action_retry_ms));
    }
    if action_type == ACTION_TITLES && result.retryable {
        return Some(cfg.action_retry_ms);
    }
    if action_type == ACTION_PARTY && result.skipped && reason == party_not_ready_code {
        return Some(cfg.action_retry_ms);
    }
    None
}

#[derive(Debug, Clone)]
pub struct LeaseWaitEntry {
    pub clan_id: f64,
    pub until: f64,
}

#[derive(Debug, Clone)]
pub struct ReviewEventInput {
    pub clan_id: f64,
}

#[derive(Debug, Clone)]
pub struct OpenActionRow {
    pub clan_id: f64,
    pub action_type: String,
    pub status: String,
    pub lease_until: f64,
    pub available_at: f64,
}

#[derive(Debug, Clone)]
pub struct ClanLevelEntry {
    pub clan_id: f64,
    pub level: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReviewEnqueuePlan {
    pub event_index: u32,
    pub clan_id: f64,
    pub action_type: String,
    pub priority: u32,
    pub coalesce_pending: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReviewScheduleOut {
    pub expired_lease_wait_clans: Vec<f64>,
    pub lease_wait_updates: Vec<LeaseWaitEntry>,
    pub requeue_pending_review_clans: Vec<f64>,
    pub enqueues: Vec<ReviewEnqueuePlan>,
}

impl PartialEq for LeaseWaitEntry {
    fn eq(&self, other: &Self) -> bool {
        f64_key(self.clan_id) == f64_key(other.clan_id) && f64_key(self.until) == f64_key(other.until)
    }
}

pub fn plan_review_schedule(
    now: f64,
    lease_waits: &[LeaseWaitEntry],
    events: &[ReviewEventInput],
    open_rows: &[OpenActionRow],
    clan_levels: &[ClanLevelEntry],
) -> ReviewScheduleOut {
    let mut expired_lease_wait_clans = Vec::new();
    let mut current_waits: HashMap<u64, f64> = HashMap::with_capacity(lease_waits.len());
    for entry in lease_waits {
        // Mirror JS `if (until > at) continue;` so NaN also releases.
        if !(entry.until > now) {
            expired_lease_wait_clans.push(entry.clan_id);
        } else {
            current_waits.insert(f64_key(entry.clan_id), entry.until);
        }
    }

    if events.is_empty() {
        return ReviewScheduleOut {
            expired_lease_wait_clans,
            lease_wait_updates: Vec::new(),
            requeue_pending_review_clans: Vec::new(),
            enqueues: Vec::new(),
        };
    }

    let mut open: HashMap<(u64, &str), &OpenActionRow> = HashMap::with_capacity(open_rows.len());
    for row in open_rows {
        let cid = finite_or(row.clan_id, 0.0);
        let key = (f64_key(cid), row.action_type.as_str());
        let replace = match open.get(&key) {
            Some(existing) => existing.status != "pending",
            None => true,
        };
        if replace {
            open.insert(key, row);
        }
    }

    let mut levels: HashMap<u64, f64> = HashMap::with_capacity(clan_levels.len());
    for entry in clan_levels {
        if let Some(lv) = entry.level {
            if lv.is_finite() {
                levels.insert(f64_key(finite_or(entry.clan_id, 0.0)), lv);
            }
        }
    }

    let mut lease_wait_updates = Vec::new();
    let mut requeue_pending_review_clans = Vec::new();
    let mut enqueues = Vec::new();

    for (idx, event) in events.iter().enumerate() {
        let cid_num = finite_or(event.clan_id, 0.0);
        let cid_key = f64_key(cid_num);
        let level = levels.get(&cid_key).copied();

        for action_type in [ACTION_PLAN, ACTION_SUPPLIES] {
            if action_type == ACTION_SUPPLIES {
                if let Some(lv) = level {
                    if lv < 1.0 {
                        continue;
                    }
                }
            }
            if let Some(active) = open.get(&(cid_key, action_type)) {
                if active.status == "running" {
                    let until = finite_or(active.lease_until, 0.0);
                    if until > now {
                        let prev = current_waits.get(&cid_key).copied().unwrap_or(0.0);
                        let next_until = js_max(prev, until);
                        current_waits.insert(cid_key, next_until);
                        lease_wait_updates.push(LeaseWaitEntry {
                            clan_id: event.clan_id,
                            until: next_until,
                        });
                    } else {
                        requeue_pending_review_clans.push(event.clan_id);
                    }
                }
                if active.status == "running"
                    || action_type != ACTION_PLAN
                    || finite_or(active.available_at, 0.0) <= now
                {
                    continue;
                }
            }
            enqueues.push(ReviewEnqueuePlan {
                event_index: idx as u32,
                clan_id: event.clan_id,
                action_type: action_type.to_string(),
                priority: if action_type == ACTION_PLAN { 75 } else { 40 },
                coalesce_pending: action_type == ACTION_PLAN,
            });
        }
    }

    ReviewScheduleOut {
        expired_lease_wait_clans,
        lease_wait_updates,
        requeue_pending_review_clans,
        enqueues,
    }
}

#[derive(Debug, Clone)]
pub struct BootstrapClanInput {
    pub clan_id: f64,
    pub updated_at: f64,
}

#[derive(Debug, Clone)]
pub struct BootstrapTitleClanInput {
    pub clan_id: f64,
    pub member_count: f64,
    pub member_id_sum: f64,
    pub max_member_id: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BootstrapPlanEntry {
    pub clan_id: f64,
    pub action_key: String,
    pub roster_key: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BootstrapPlanOut {
    pub recovery_plans: Vec<BootstrapPlanEntry>,
    pub title_plans: Vec<BootstrapPlanEntry>,
}

pub fn plan_bootstrap_actions(
    clans: &[BootstrapClanInput],
    title_clans: &[BootstrapTitleClanInput],
    recovery_version: u32,
) -> BootstrapPlanOut {
    let recovery_plans = clans
        .iter()
        .map(|c| {
            let cid = finite_or(c.clan_id, 0.0);
            let upd = finite_or(c.updated_at, 0.0);
            let upd_or_zero = if upd == 0.0 { 0.0 } else { upd };
            BootstrapPlanEntry {
                clan_id: c.clan_id,
                action_key: format!(
                    "clan:{}:recovery:v{}:{}",
                    js_num_str(cid),
                    recovery_version,
                    js_num_str(upd_or_zero)
                ),
                roster_key: String::new(),
            }
        })
        .collect();

    let title_plans = title_clans
        .iter()
        .map(|c| {
            let cid = finite_or(c.clan_id, 0.0);
            let count = finite_or(c.member_count, 0.0);
            let sum = finite_or(c.member_id_sum, 0.0);
            let max_id = finite_or(c.max_member_id, 0.0);
            let roster_key = format!(
                "{}:{}:{}",
                js_num_str(count),
                js_num_str(sum),
                js_num_str(max_id)
            );
            BootstrapPlanEntry {
                clan_id: c.clan_id,
                action_key: format!("clan:{}:titles:v1:{}", js_num_str(cid), roster_key),
                roster_key,
            }
        })
        .collect();

    BootstrapPlanOut {
        recovery_plans,
        title_plans,
    }
}

#[derive(Debug, Clone)]
pub struct TitleReviewMemberInput {
    pub character_id: f64,
    pub has_title: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TitleReviewPlanOut {
    pub should_schedule: bool,
    pub reason: String,
    pub action_key: String,
    pub roster_key: String,
    pub missing_ids: Vec<f64>,
}

pub fn plan_title_review(
    has_clan: bool,
    clan_id: f64,
    clan_level: f64,
    clan_mode: &str,
    titles_available: bool,
    members: &[TitleReviewMemberInput],
) -> TitleReviewPlanOut {
    if !has_clan
        || clan_mode == "player_managed"
        || finite_or(clan_level, 0.0) < 3.0
        || !titles_available
    {
        return TitleReviewPlanOut {
            should_schedule: false,
            reason: "titles_disabled_or_unavailable".to_string(),
            action_key: String::new(),
            roster_key: String::new(),
            missing_ids: Vec::new(),
        };
    }

    let mut member_ids: Vec<f64> = members
        .iter()
        .map(|m| finite_or(m.character_id, 0.0))
        .filter(|&id| id != 0.0)
        .collect();
    member_ids.sort_by(|a, b| f64_cmp_asc(*a, *b));

    let mut missing_ids: Vec<f64> = members
        .iter()
        .filter(|m| !m.has_title)
        .map(|m| finite_or(m.character_id, 0.0))
        .filter(|&id| id != 0.0)
        .collect();
    missing_ids.sort_by(|a, b| f64_cmp_asc(*a, *b));

    if missing_ids.is_empty() {
        return TitleReviewPlanOut {
            should_schedule: false,
            reason: "titles_complete".to_string(),
            action_key: String::new(),
            roster_key: String::new(),
            missing_ids: Vec::new(),
        };
    }

    let sum: f64 = member_ids.iter().copied().sum();
    let last: f64 = member_ids.last().copied().unwrap_or(0.0);
    let roster_key = format!(
        "{}:{}:{}",
        member_ids.len(),
        js_num_str(sum),
        js_num_str(last)
    );
    let action_key = format!(
        "clan:{}:titles:v1:{}",
        js_num_str(finite_or(clan_id, 0.0)),
        roster_key
    );

    TitleReviewPlanOut {
        should_schedule: true,
        reason: String::new(),
        action_key,
        roster_key,
        missing_ids,
    }
}

#[derive(Debug, Clone)]
pub struct ScheduleNextInput {
    pub has_clan: bool,
    pub clan_id: f64,
    pub clan_level_raw: f64,
    pub clan_mode: String,
    pub has_goal: bool,
    pub goal_type: String,
    pub goal_status: String,
    pub goal_controlled_by: String,
    pub goal_target_level_raw: f64,
    pub goal_plan_kind: String,
    pub goal_updated_at_raw: f64,
    pub player_action_type: Option<String>,
    pub parent_action_id_raw: f64,
    pub delay_ms_raw: f64,
    pub now: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScheduleNextOut {
    pub should_schedule: bool,
    pub action_type: String,
    pub action_key: String,
    pub priority: u32,
    pub available_at: f64,
    pub parent_action_id: f64,
    pub goal_updated_at: f64,
    pub goal_type: String,
    pub plan_kind: String,
}

pub fn plan_schedule_next(input: &ScheduleNextInput) -> ScheduleNextOut {
    let action_type = match action_type_for(
        input.has_clan,
        input.has_goal,
        input.clan_level_raw,
        &input.clan_mode,
        &input.goal_type,
        &input.goal_status,
        &input.goal_controlled_by,
        input.goal_target_level_raw,
        &input.goal_plan_kind,
        input.player_action_type.as_deref(),
    ) {
        Some(t) => t,
        None => {
            return ScheduleNextOut {
                should_schedule: false,
                action_type: String::new(),
                action_key: String::new(),
                priority: 0,
                available_at: 0.0,
                parent_action_id: 0.0,
                goal_updated_at: 0.0,
                goal_type: String::new(),
                plan_kind: String::new(),
            }
        }
    };

    let delay = js_max(
        0.0,
        if input.delay_ms_raw.is_finite() && input.delay_ms_raw != 0.0 {
            input.delay_ms_raw
        } else {
            0.0
        },
    );
    let goal_updated_at = if input.goal_updated_at_raw.is_finite() && input.goal_updated_at_raw != 0.0
    {
        input.goal_updated_at_raw
    } else {
        0.0
    };
    let priority = if action_type == ACTION_PLAN || action_type == ACTION_CONTRIBUTION {
        75
    } else {
        50
    };
    let action_key = format!(
        "clan:{}:after:{}:{}:{}",
        js_num_str(input.clan_id),
        js_num_str(input.parent_action_id_raw),
        action_type,
        js_num_str(goal_updated_at)
    );

    ScheduleNextOut {
        should_schedule: true,
        action_type,
        action_key,
        priority,
        available_at: input.now + delay,
        parent_action_id: input.parent_action_id_raw,
        goal_updated_at,
        goal_type: input.goal_type.clone(),
        plan_kind: input.goal_plan_kind.clone(),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BatchParamsOut {
    pub budget_ms: f64,
    pub safe_limit: f64,
}

pub fn compute_batch_params(
    options_limit: f64,
    options_budget_ms: f64,
    config_action_batch_size: f64,
    config_resolve_budget_ms: f64,
) -> BatchParamsOut {
    let budget_ms = js_max(
        1.0,
        finite_or(options_budget_ms, config_resolve_budget_ms),
    );
    let limit_num = finite_or(options_limit, config_action_batch_size);
    let safe_limit = js_max(1.0, js_min(100.0, limit_num.floor()));
    BatchParamsOut {
        budget_ms,
        safe_limit,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExecutionWindowOut {
    pub effective_lease_ms: f64,
    pub deadline_at: f64,
}

pub fn compute_execution_window(
    now: f64,
    requested_deadline: f64,
    is_accelerated: bool,
    raw_scale: f64,
    action_lease_ms: f64,
) -> ExecutionWindowOut {
    let scale = js_max(1.0, raw_scale);
    let effective_lease_ms = if is_accelerated {
        js_max(action_lease_ms, js_round_pos(20000.0 * scale))
    } else {
        action_lease_ms
    };
    let lease_deadline = now + js_max(1.0, ((effective_lease_ms - 1000.0) / scale).floor());
    let deadline_at = if requested_deadline.is_finite() {
        js_min(requested_deadline, lease_deadline)
    } else {
        lease_deadline
    };
    ExecutionWindowOut {
        effective_lease_ms,
        deadline_at,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoalExecutionPlanOut {
    /// `"below3_production_chain" | "player_order" | "goal_resolve"`
    pub mode: String,
    pub market_no_offer: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn plan_goal_execution(
    clan_level_raw: f64,
    clan_mode: &str,
    goal_controlled_by: &str,
    goal_status: &str,
    recruitment_owner_section: &str,
    payload_reason: &str,
    payload_reasons: &[String],
    market_no_offer_code: &str,
) -> GoalExecutionPlanOut {
    let clan_level = finite_or(clan_level_raw, 0.0);
    let has_reason = |target: &str| -> bool {
        payload_reason == target || payload_reasons.iter().any(|r| r == target)
    };
    let below3_production = clan_level < 3.0
        && (has_reason("equipment_goal_completed")
            || (recruitment_owner_section == "productionGoal"
                && (has_reason("recruitment_input") || has_reason("runtime_bootstrap"))));
    if below3_production {
        return GoalExecutionPlanOut {
            mode: "below3_production_chain".to_string(),
            market_no_offer: false,
        };
    }
    if clan_mode == "player_managed"
        && goal_controlled_by == "player"
        && goal_status != "completed"
    {
        return GoalExecutionPlanOut {
            mode: "player_order".to_string(),
            market_no_offer: payload_reason == market_no_offer_code,
        };
    }
    GoalExecutionPlanOut {
        mode: "goal_resolve".to_string(),
        market_no_offer: false,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActionOutcomeOut {
    pub event_wait: bool,
    pub ok: bool,
    pub reason_code: String,
    pub retry_delay: Option<f64>,
    pub defer_reason_code: Option<String>,
}

pub fn evaluate_action_outcome(
    action_type: &str,
    result: &ActionResultInput,
    is_autonomous_party_clan: bool,
    party_not_ready_code: &str,
    cfg: &ActionDelayConfig,
) -> ActionOutcomeOut {
    let reason = result.reason_str();
    let event_wait =
        action_type == ACTION_PARTY && reason == party_not_ready_code && is_autonomous_party_clan;
    let ok = result.ok || event_wait;
    let reason_code = if !reason.is_empty() {
        reason.to_string()
    } else if ok {
        String::new()
    } else {
        "clan_action_failed".to_string()
    };
    let retry_delay = if event_wait {
        None
    } else {
        deferred_retry_delay(action_type, result, party_not_ready_code, cfg)
    };
    let defer_reason_code = if action_type == ACTION_TITLES && result.retryable {
        Some(reason_code.clone())
    } else {
        None
    };

    ActionOutcomeOut {
        event_wait,
        ok,
        reason_code,
        retry_delay,
        defer_reason_code,
    }
}

#[derive(Debug, Clone)]
pub struct ActionFollowUpInput {
    pub action_type: String,
    pub ok: bool,
    pub has_clan: bool,
    pub clan_level_raw: f64,
    pub clan_mode: String,
    pub has_goal: bool,
    pub goal_type: String,
    pub goal_status: String,
    pub goal_controlled_by: String,
    pub goal_target_level_raw: f64,
    pub goal_plan_kind: String,
    pub goal_policy_strategy: String,
    pub strategy_active: bool,
    pub strategy_last_decision_at: f64,
    pub player_order_action_type: Option<String>,
    pub market_no_offer_code: String,
    pub result: ActionResultInput,
    pub cfg: ActionDelayConfig,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActionFollowUpOut {
    pub schedule_title_review: bool,
    pub schedule_production: bool,
    /// `"none" | "plan_after_level_up" | "strategy_review" | "next_goal" | "plan_after_market_miss"`
    pub follow_up_kind: String,
    pub follow_up_delay_ms: f64,
    pub strategy_review_updated_at: f64,
    pub strategy_also_schedule_goal: bool,
    pub retried: bool,
}

pub fn plan_action_follow_up(input: &ActionFollowUpInput) -> ActionFollowUpOut {
    let schedule_title_review = input.has_clan && input.action_type != ACTION_TITLES;
    let clan_level = finite_or(input.clan_level_raw, 0.0);
    let advanced = input.result.advanced_ok;
    let schedule_production = input.has_clan
        && input.ok
        && input.action_type == ACTION_PLAN
        && clan_level < 1.0
        && !advanced
        && !input.result.has_production;

    let market_miss = input.action_type == ACTION_MARKET
        && input.result.reason_or_code_market() == input.market_no_offer_code;
    let player_market_wait = market_miss
        && input.clan_mode == "player_managed"
        && input.goal_policy_strategy == "market";

    let cash_goal = input.has_clan
        && input.has_goal
        && cash_level_goal(
            input.clan_level_raw,
            &input.clan_mode,
            &input.goal_type,
            &input.goal_controlled_by,
            input.goal_target_level_raw,
        );

    let mut follow_up_kind = "none".to_string();
    let mut follow_up_delay_ms = 0.0;
    let mut strategy_review_updated_at = 0.0;
    let mut strategy_also_schedule_goal = false;
    let mut retried = false;

    if matches!(
        input.action_type.as_str(),
        ACTION_TITLES | ACTION_SUPPLIES | ACTION_PRODUCTION
    ) {
        // Auxiliary actions do not alter the goal execution chain.
    } else if input.has_clan && advanced {
        follow_up_kind = "plan_after_level_up".to_string();
    } else if input.has_clan && input.strategy_active && input.action_type == ACTION_PLAN {
        follow_up_kind = "strategy_review".to_string();
        follow_up_delay_ms = input.cfg.goal_review_ms;
        strategy_review_updated_at = input.strategy_last_decision_at;
        if input.has_goal {
            let goal_action = action_type_for(
                input.has_clan,
                input.has_goal,
                input.clan_level_raw,
                &input.clan_mode,
                &input.goal_type,
                &input.goal_status,
                &input.goal_controlled_by,
                input.goal_target_level_raw,
                &input.goal_plan_kind,
                input.player_order_action_type.as_deref(),
            );
            strategy_also_schedule_goal = goal_action.as_deref() != Some(ACTION_PLAN);
        }
    } else if input.has_clan && player_market_wait {
        follow_up_kind = "next_goal".to_string();
        follow_up_delay_ms = input.cfg.action_retry_ms;
        retried = true;
    } else if input.has_clan && market_miss {
        follow_up_kind = "plan_after_market_miss".to_string();
    } else if cash_goal && input.action_type == ACTION_CONTRIBUTION {
        // One native payment attempt per changed input.
    } else if input.has_clan
        && input.has_goal
        && !(input.action_type == ACTION_PLAN && input.goal_status == "completed" && !cash_goal)
    {
        let productive = input.ok && work_done(&input.action_type, &input.result);
        let autonomous = input.clan_mode == "autonomous";
        if !autonomous
            || (input.action_type == ACTION_PLAN && input.goal_type != "equipment")
            || productive
        {
            let delay = if autonomous {
                0.0
            } else {
                review_delay_for(
                    &input.action_type,
                    &input.goal_type,
                    &input.result,
                    input.ok,
                    Some(productive),
                    &input.cfg,
                )
            };
            follow_up_kind = "next_goal".to_string();
            follow_up_delay_ms = delay;
            retried = delay > 0.0;
        }
    }

    ActionFollowUpOut {
        schedule_title_review,
        schedule_production,
        follow_up_kind,
        follow_up_delay_ms,
        strategy_review_updated_at,
        strategy_also_schedule_goal,
        retried,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_cfg() -> ActionDelayConfig {
        ActionDelayConfig {
            action_retry_ms: 15000.0,
            equipment_review_ms: 45000.0,
            goal_review_ms: 30000.0,
        }
    }

    #[test]
    fn clean_title_and_pattern_validation_parity() {
        assert_eq!(clean_title("  Oath\t\n  Commander  "), "Oath Commander");
        assert_eq!(clean_title("   \u{FEFF}  "), "");
        assert!(is_valid_title("Oath Commander"));
        assert!(is_valid_title("A1"));
        assert!(is_valid_title("Iron's & Blade+1.:!?-"));
        // Negative controls:
        assert!(!is_valid_title("A")); // too short (1 char)
        assert!(!is_valid_title("-LeadingDash")); // must start with alphanumeric
        assert!(!is_valid_title("A".repeat(33).as_str())); // > 32 chars
        assert!(!is_valid_title("Bad@Title")); // disallowed '@'
        assert!(!is_valid_title("Кириллица")); // non-ASCII
    }

    #[test]
    fn title_snapshot_sorts_leader_first_and_batches_eight() {
        let mut members = Vec::new();
        for i in 0..10 {
            members.push(TitleMemberInput {
                character_id: (910 - i) as f64,
                name: format!("M{i}"),
                title: if i == 5 { "Oathkeeper".into() } else { "".into() },
                level: 40.0,
                class_id: Some(16.0),
                class_name: Some("Bishop".into()),
                role: "healer".into(),
            });
        }
        // Invalid/zero member ID should be filtered out.
        members.push(TitleMemberInput {
            character_id: f64::NAN,
            name: "Bad".into(),
            title: "".into(),
            level: 1.0,
            class_id: None,
            class_name: None,
            role: "dps".into(),
        });

        let snap = build_title_snapshot(&TitleSnapshotInput {
            clan_id: 89.0,
            clan_name: "IronOath".into(),
            clan_level: 3.0,
            leader_id: 901.0,
            current_goal: None,
            members,
        });

        assert_eq!(snap.member_count, 10);
        assert!(snap.members[0].leader);
        assert_eq!(snap.members[0].character_id, 901.0);
        assert_eq!(snap.missing_member_ids.len(), 8);
        assert_eq!(snap.missing_member_ids[0], 901.0);
        assert!(snap.has_more_titles);
        assert_eq!(
            snap.key,
            "clan:89:titles:v1:901,902,903,904,906,907,908,909"
        );
    }

    #[test]
    fn validate_assignments_accepts_valid_and_rejects_duplicates_or_existing() {
        let expected = vec![801.0, 802.0];
        let existing = vec!["Oathkeeper".to_string()];

        // Positive control
        let ok = validate_title_assignments(
            &expected,
            &existing,
            true,
            &[
                TitleAssignmentInput {
                    character_id: 801.0,
                    title: "  Oath  Commander ".into(),
                },
                TitleAssignmentInput {
                    character_id: 802.0,
                    title: "Dawn Grace".into(),
                },
            ],
        );
        assert!(ok.ok);
        assert_eq!(ok.assignments.unwrap()[0].title, "Oath Commander");

        // Negative control: case-insensitive collision with existing title
        let dup_existing = validate_title_assignments(
            &expected,
            &existing,
            true,
            &[
                TitleAssignmentInput {
                    character_id: 801.0,
                    title: "oathkeeper".into(),
                },
                TitleAssignmentInput {
                    character_id: 802.0,
                    title: "Dawn Grace".into(),
                },
            ],
        );
        assert!(!dup_existing.ok);
        assert_eq!(dup_existing.code.as_deref(), Some("invalid_clan_titles"));

        // Negative control: duplicate within batch
        let dup_batch = validate_title_assignments(
            &expected,
            &existing,
            true,
            &[
                TitleAssignmentInput {
                    character_id: 801.0,
                    title: "Same".into(),
                },
                TitleAssignmentInput {
                    character_id: 802.0,
                    title: "same".into(),
                },
            ],
        );
        assert!(!dup_batch.ok);

        // Negative control: unexpected member id
        let bad_id = validate_title_assignments(
            &expected,
            &existing,
            true,
            &[
                TitleAssignmentInput {
                    character_id: 999.0,
                    title: "Valid One".into(),
                },
                TitleAssignmentInput {
                    character_id: 802.0,
                    title: "Valid Two".into(),
                },
            ],
        );
        assert!(!bad_id.ok);
    }

    #[test]
    fn action_type_and_review_delay_and_deferred_retry_parity() {
        let cfg = test_cfg();
        assert_eq!(
            action_type_for(
                true,
                true,
                3.0,
                "autonomous",
                "level",
                "executing",
                "",
                4.0,
                "alliance_trial",
                None
            )
            .as_deref(),
            Some(ACTION_CONTRIBUTION)
        );
        assert_eq!(
            action_type_for(
                true,
                true,
                1.0,
                "autonomous",
                "level",
                "completed",
                "",
                2.0,
                "contribution",
                None
            )
            .as_deref(),
            Some(ACTION_CONTRIBUTION)
        );
        // Negative control: completed non-cash goal returns None
        assert_eq!(
            action_type_for(
                true,
                true,
                2.0,
                "autonomous",
                "item",
                "completed",
                "",
                0.0,
                "farm",
                None
            ),
            None
        );

        let changed = ActionResultInput {
            changed: true,
            ..Default::default()
        };
        assert_eq!(
            review_delay_for(ACTION_PLAN, "equipment", &changed, true, None, &cfg),
            45000.0
        );
        assert_eq!(
            review_delay_for(ACTION_PLAN, "level", &ActionResultInput::default(), true, None, &cfg),
            30000.0
        );
        assert_eq!(
            review_delay_for(ACTION_PLAN, "level", &changed, true, None, &cfg),
            0.0
        );

        let pending_llm = ActionResultInput {
            pending: true,
            reason: "clan_llm_pending".into(),
            ..Default::default()
        };
        assert_eq!(
            deferred_retry_delay(ACTION_PLAN, &pending_llm, "party_not_ready", &cfg),
            Some(1000.0)
        );
        let party_skip = ActionResultInput {
            skipped: true,
            code: "party_not_ready".into(),
            ..Default::default()
        };
        assert_eq!(
            deferred_retry_delay(ACTION_PARTY, &party_skip, "party_not_ready", &cfg),
            Some(15000.0)
        );
        // Negative control: unrelated skip returns None
        let other_skip = ActionResultInput {
            skipped: true,
            code: "other".into(),
            ..Default::default()
        };
        assert_eq!(
            deferred_retry_delay(ACTION_PARTY, &other_skip, "party_not_ready", &cfg),
            None
        );
    }

    #[test]
    fn review_schedule_lease_wait_and_pending_coalesce() {
        let plan = plan_review_schedule(
            1000.0,
            &[
                LeaseWaitEntry {
                    clan_id: 5.0,
                    until: 900.0,
                },
                LeaseWaitEntry {
                    clan_id: 6.0,
                    until: f64::NAN,
                },
            ],
            &[
                ReviewEventInput { clan_id: 7.0 },
                ReviewEventInput { clan_id: 8.0 },
                ReviewEventInput { clan_id: 9.0 },
            ],
            &[
                OpenActionRow {
                    clan_id: 7.0,
                    action_type: ACTION_PLAN.into(),
                    status: "running".into(),
                    lease_until: 1050.0,
                    available_at: 0.0,
                },
                OpenActionRow {
                    clan_id: 8.0,
                    action_type: ACTION_PLAN.into(),
                    status: "running".into(),
                    lease_until: 999.0,
                    available_at: 0.0,
                },
                // Delayed pending goal_plan on clan 9 should be re-enqueued; supplies pending should not.
                OpenActionRow {
                    clan_id: 9.0,
                    action_type: ACTION_PLAN.into(),
                    status: "pending".into(),
                    lease_until: 0.0,
                    available_at: 5000.0,
                },
                OpenActionRow {
                    clan_id: 9.0,
                    action_type: ACTION_SUPPLIES.into(),
                    status: "pending".into(),
                    lease_until: 0.0,
                    available_at: 5000.0,
                },
            ],
            &[ClanLevelEntry {
                clan_id: 9.0,
                level: Some(0.0),
            }],
        );

        assert_eq!(plan.expired_lease_wait_clans, vec![5.0, 6.0]);
        assert_eq!(
            plan.lease_wait_updates,
            vec![LeaseWaitEntry {
                clan_id: 7.0,
                until: 1050.0
            }]
        );
        assert_eq!(plan.requeue_pending_review_clans, vec![8.0]);
        // Clans 7 and 8 have no known level, so supplies are still enqueued for both;
        // clan 9 is level 0 (no supplies) with a delayed pending plan that is re-enqueued.
        assert_eq!(plan.enqueues.len(), 3);
        assert_eq!(plan.enqueues[0].clan_id, 7.0);
        assert_eq!(plan.enqueues[0].action_type, ACTION_SUPPLIES);
        assert_eq!(plan.enqueues[1].clan_id, 8.0);
        assert_eq!(plan.enqueues[1].action_type, ACTION_SUPPLIES);
        assert_eq!(plan.enqueues[2].clan_id, 9.0);
        assert_eq!(plan.enqueues[2].action_type, ACTION_PLAN);
    }

    #[test]
    fn follow_up_and_execution_window_edge_cases() {
        let win = compute_execution_window(10_000.0, f64::NAN, true, 10.0, 120_000.0);
        assert_eq!(win.effective_lease_ms, 200_000.0);
        assert_eq!(win.deadline_at, 10_000.0 + 19_900.0);

        let capped = compute_execution_window(10_000.0, 15_000.0, false, 1.0, 120_000.0);
        assert_eq!(capped.deadline_at, 15_000.0);

        let batch = compute_batch_params(f64::NAN, f64::NAN, 500.0, 80.0);
        assert_eq!(batch.safe_limit, 100.0);
        assert_eq!(batch.budget_ms, 80.0);

        let follow = plan_action_follow_up(&ActionFollowUpInput {
            action_type: ACTION_MARKET.into(),
            ok: false,
            has_clan: true,
            clan_level_raw: 2.0,
            clan_mode: "player_managed".into(),
            has_goal: true,
            goal_type: "item".into(),
            goal_status: "executing".into(),
            goal_controlled_by: "player".into(),
            goal_target_level_raw: 0.0,
            goal_plan_kind: "market".into(),
            goal_policy_strategy: "market".into(),
            strategy_active: false,
            strategy_last_decision_at: 0.0,
            player_order_action_type: Some(ACTION_MARKET.into()),
            market_no_offer_code: "market_no_offer".into(),
            result: ActionResultInput {
                reason: "market_no_offer".into(),
                ..Default::default()
            },
            cfg: test_cfg(),
        });
        assert!(follow.schedule_title_review);
        assert!(!follow.schedule_production);
        assert_eq!(follow.follow_up_kind, "next_goal");
        assert_eq!(follow.follow_up_delay_ms, 15000.0);
        assert!(follow.retried);
    }

    #[test]
    fn bootstrap_title_review_schedule_next_and_goal_exec_parity() {
        let boot = plan_bootstrap_actions(
            &[BootstrapClanInput {
                clan_id: 12.0,
                updated_at: 456.0,
            }],
            &[BootstrapTitleClanInput {
                clan_id: 12.0,
                member_count: 3.0,
                member_id_sum: 306.0,
                max_member_id: 103.0,
            }],
            5,
        );
        assert_eq!(boot.recovery_plans[0].action_key, "clan:12:recovery:v5:456");
        assert_eq!(boot.title_plans[0].roster_key, "3:306:103");
        assert_eq!(boot.title_plans[0].action_key, "clan:12:titles:v1:3:306:103");

        let title_plan = plan_title_review(
            true,
            12.0,
            3.0,
            "autonomous",
            true,
            &[
                TitleReviewMemberInput {
                    character_id: 103.0,
                    has_title: false,
                },
                TitleReviewMemberInput {
                    character_id: 101.0,
                    has_title: true,
                },
                TitleReviewMemberInput {
                    character_id: 102.0,
                    has_title: false,
                },
            ],
        );
        assert!(title_plan.should_schedule);
        assert_eq!(title_plan.missing_ids, vec![102.0, 103.0]);
        assert_eq!(title_plan.roster_key, "3:306:103");

        // Negative control: player_managed skips title review
        let skip_title = plan_title_review(true, 12.0, 3.0, "player_managed", true, &[]);
        assert!(!skip_title.should_schedule);
        assert_eq!(skip_title.reason, "titles_disabled_or_unavailable");

        let next = plan_schedule_next(&ScheduleNextInput {
            has_clan: true,
            clan_id: 12.0,
            clan_level_raw: 2.0,
            clan_mode: "autonomous".into(),
            has_goal: true,
            goal_type: "item".into(),
            goal_status: "executing".into(),
            goal_controlled_by: "".into(),
            goal_target_level_raw: 0.0,
            goal_plan_kind: "market".into(),
            goal_updated_at_raw: 999.0,
            player_action_type: None,
            parent_action_id_raw: 55.0,
            delay_ms_raw: -10.0,
            now: 1000.0,
        });
        assert!(next.should_schedule);
        assert_eq!(next.action_type, ACTION_MARKET);
        assert_eq!(next.priority, 50);
        assert_eq!(next.available_at, 1000.0);
        assert_eq!(next.action_key, "clan:12:after:55:market:999");

        let exec_mode = plan_goal_execution(
            2.0,
            "autonomous",
            "",
            "executing",
            "productionGoal",
            "",
            &["recruitment_input".into()],
            "market_no_offer",
        );
        assert_eq!(exec_mode.mode, "below3_production_chain");

        let outcome = evaluate_action_outcome(
            ACTION_PARTY,
            &ActionResultInput {
                ok: false,
                skipped: true,
                code: "party_not_ready".into(),
                ..Default::default()
            },
            true,
            "party_not_ready",
            &test_cfg(),
        );
        assert!(outcome.event_wait);
        assert!(outcome.ok);
        assert_eq!(outcome.retry_delay, None);
    }
}
