#![forbid(unsafe_code)]
//! Pure-safe domain kernels for Track 1 Population State (`BackgroundPartyState`,
//! `PopulationStatus`, `PersistentStateRetention`).
//! Zero external dependencies, zero `napi` dependencies, zero global mutable state.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use crate::{f64_cmp_desc, finite_or};

// ===========================================================================
// Shared numeric & formatting helpers
// ===========================================================================

#[inline]
pub fn f64_key(v: f64) -> u64 {
    if v == 0.0 {
        0.0_f64.to_bits()
    } else if v.is_nan() {
        f64::NAN.to_bits()
    } else {
        v.to_bits()
    }
}

#[inline]
pub fn is_truthy_js_num(v: f64) -> bool {
    !v.is_nan() && v != 0.0
}

#[inline]
pub fn num_or_zero(v: f64) -> f64 {
    if is_truthy_js_num(v) {
        v
    } else {
        0.0
    }
}

#[inline]
pub fn js_round(v: f64) -> f64 {
    if !v.is_finite() {
        return v;
    }
    if v >= -0.5 && v < 0.0 {
        return 0.0;
    }
    (v + 0.5).floor()
}

#[inline]
pub fn fmt_js_num(v: f64) -> String {
    if v == 0.0 {
        return "0".to_string();
    }
    if v.is_nan() {
        return "NaN".to_string();
    }
    if v.is_infinite() {
        return if v.is_sign_positive() {
            "Infinity"
        } else {
            "-Infinity"
        }
        .to_string();
    }
    if v.fract() == 0.0 && v.abs() < 9_007_199_254_740_992.0 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

#[inline]
pub fn fmt_round(v: f64) -> String {
    fmt_js_num(js_round(v))
}

#[inline]
pub fn fmt_fixed(v: f64, decimals: usize) -> String {
    if v.is_nan() {
        return "NaN".to_string();
    }
    if v.is_infinite() {
        return if v.is_sign_positive() {
            "Infinity"
        } else {
            "-Infinity"
        }
        .to_string();
    }
    let clean = if v == 0.0 { 0.0 } else { v };
    format!("{clean:.decimals$}")
}

#[inline]
fn mb_or_dash(bytes: f64) -> String {
    if is_truthy_js_num(bytes) {
        fmt_round(bytes / 1_048_576.0)
    } else {
        "-".to_string()
    }
}

#[inline]
fn locale_cmp_ascii(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_ascii_lowercase()
        .cmp(&b.to_ascii_lowercase())
        .then_with(|| a.cmp(b))
}

// ===========================================================================
// 1. BackgroundPartyState Kernel
// ===========================================================================

#[derive(Clone, Debug, PartialEq)]
pub struct MembershipResult {
    pub leader_id: f64,
    pub member_ids: Vec<f64>,
}

pub fn normalize_membership(leader_id: f64, raw_member_ids: &[f64]) -> MembershipResult {
    let mut seen = HashSet::with_capacity(raw_member_ids.len());
    let mut member_ids = Vec::with_capacity(raw_member_ids.len());
    for &id in raw_member_ids {
        if !is_truthy_js_num(id) {
            continue;
        }
        let key = f64_key(id);
        if seen.insert(key) {
            member_ids.push(id);
        }
    }
    let requested = if is_truthy_js_num(leader_id) {
        leader_id
    } else {
        0.0
    };
    let req_key = f64_key(requested);
    let resolved_leader = if is_truthy_js_num(requested)
        && member_ids.iter().any(|&m| f64_key(m) == req_key)
    {
        requested
    } else {
        member_ids.first().copied().unwrap_or(0.0)
    };
    MembershipResult {
        leader_id: resolved_leader,
        member_ids,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PreparePartyInput {
    pub party_id: String,
    pub status: String,
    pub leader_id: f64,
    pub member_ids: Vec<f64>,
    pub party_min_size: f64,
    pub started_at: f64,
    pub next_resolve_at: f64,
    pub cohesion: Option<f64>,
    pub risk: Option<f64>,
    pub now_ms: f64,
    pub current_goal_ver: f64,
    pub next_goal_ver: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PreparedPartyOutput {
    pub leader_id: f64,
    pub member_ids: Vec<f64>,
    pub status: String,
    pub started_at: f64,
    pub next_resolve_at: Option<f64>,
    pub row_cohesion: f64,
    pub snapshot_cohesion: f64,
    pub row_risk: f64,
    pub snapshot_risk: f64,
    pub updated_at: f64,
    pub merge_current_goal: bool,
}

pub fn prepare_party_commit(input: &PreparePartyInput) -> Option<PreparedPartyOutput> {
    if input.party_id.is_empty() {
        return None;
    }
    let status = if input.status.is_empty() {
        "active".to_string()
    } else {
        input.status.clone()
    };
    let membership = normalize_membership(input.leader_id, &input.member_ids);
    if status == "active"
        && (membership.member_ids.is_empty()
            || (membership.member_ids.len() as f64) < input.party_min_size)
    {
        return None;
    }
    let cur_ver = num_or_zero(input.current_goal_ver);
    let nxt_ver = num_or_zero(input.next_goal_ver);
    let merge_current_goal = cur_ver > nxt_ver;
    let started_at = if is_truthy_js_num(input.started_at) {
        input.started_at
    } else {
        input.now_ms
    };
    let next_resolve_at = if is_truthy_js_num(input.next_resolve_at) {
        Some(input.next_resolve_at)
    } else {
        None
    };
    let row_cohesion = input.cohesion.unwrap_or(0.65);
    let snapshot_cohesion = num_or_zero(row_cohesion);
    let row_risk = input.risk.unwrap_or(0.25);
    let snapshot_risk = num_or_zero(row_risk);

    Some(PreparedPartyOutput {
        leader_id: membership.leader_id,
        member_ids: membership.member_ids,
        status,
        started_at,
        next_resolve_at,
        row_cohesion,
        snapshot_cohesion,
        row_risk,
        snapshot_risk,
        updated_at: input.now_ms,
        merge_current_goal,
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct PartyTraceSnapshot {
    pub party_id: String,
    pub status: String,
    pub revision: f64,
    pub leader_id: f64,
    pub member_ids: Vec<f64>,
    pub spot_id: Option<String>,
    pub objective_reason: Option<String>,
    pub party_break_reason: Option<String>,
    pub raid_encounter_status: Option<String>,
    pub raid_boss_npc_id: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PartyTraceEvent {
    pub kind: String,
    pub bot: f64,
    pub party: String,
    pub phase: String,
    pub members: Option<u32>,
    pub reason: Option<String>,
    pub spot: Option<String>,
    pub outcome: Option<String>,
    pub npc_id: Option<f64>,
}

#[inline]
fn is_live_status(status: &str) -> bool {
    status == "active" || status == "hot"
}

pub fn compute_party_trace_events(
    current: Option<&PartyTraceSnapshot>,
    next: &PartyTraceSnapshot,
) -> Vec<PartyTraceEvent> {
    let mut events = Vec::new();
    let bot = next.leader_id;
    let Some(cur) = current else {
        if is_live_status(&next.status) && next.revision == 0.0 {
            let reason = match &next.objective_reason {
                Some(r) if !r.is_empty() => r.clone(),
                _ => "none".to_string(),
            };
            events.push(PartyTraceEvent {
                kind: "party".to_string(),
                bot,
                party: next.party_id.clone(),
                phase: "formed".to_string(),
                members: Some(next.member_ids.len() as u32),
                reason: Some(reason),
                spot: Some(next.spot_id.clone().unwrap_or_default()),
                outcome: None,
                npc_id: None,
            });
        }
        return events;
    };

    if !is_live_status(&next.status) {
        let reason = match &next.party_break_reason {
            Some(r) if !r.is_empty() => r.clone(),
            _ => "unnamed".to_string(),
        };
        events.push(PartyTraceEvent {
            kind: "party".to_string(),
            bot: cur.leader_id,
            party: next.party_id.clone(),
            phase: "dissolved".to_string(),
            members: Some(cur.member_ids.len() as u32),
            reason: Some(reason),
            spot: None,
            outcome: Some(next.status.clone()),
            npc_id: None,
        });
    } else {
        let before: HashSet<u64> = cur.member_ids.iter().map(|&id| f64_key(id)).collect();
        for &id in &next.member_ids {
            if !before.contains(&f64_key(id)) {
                events.push(PartyTraceEvent {
                    kind: "party".to_string(),
                    bot: id,
                    party: next.party_id.clone(),
                    phase: "joined".to_string(),
                    members: None,
                    reason: None,
                    spot: None,
                    outcome: None,
                    npc_id: None,
                });
            }
        }
    }

    if let Some(raid) = next.raid_encounter_status.as_deref() {
        if (raid == "defeated" || raid == "failed")
            && cur.raid_encounter_status.as_deref() != Some(raid)
        {
            let npc_id = if is_truthy_js_num(next.raid_boss_npc_id) {
                Some(next.raid_boss_npc_id)
            } else {
                None
            };
            events.push(PartyTraceEvent {
                kind: "raid".to_string(),
                bot,
                party: next.party_id.clone(),
                phase: "outcome".to_string(),
                members: None,
                reason: None,
                spot: None,
                outcome: Some(raid.to_string()),
                npc_id,
            });
        }
    }
    events
}

#[derive(Clone, Debug, PartialEq)]
struct ActiveIndexEntry {
    leader_key: u64,
    clan_key: u64,
    goal_key: String,
    order: u64,
}

#[derive(Clone, Debug, PartialEq)]
struct RaidIndexEntry {
    boss_key: f64,
    boss_bits: u64,
    status: String,
    order: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AcceptOutcome {
    pub unchanged: bool,
    pub raid_boss_changed: bool,
    pub boss_key: f64,
    pub live_status: bool,
}

#[derive(Default, Debug)]
pub struct PartyIndexState {
    accepted_stamps: HashMap<String, u32>,
    cache_generation: u64,
    indexed: HashMap<String, ActiveIndexEntry>,
    by_leader: HashMap<u64, HashSet<String>>,
    by_objective_clan: HashMap<u64, HashSet<String>>,
    by_goal_key: HashMap<String, HashSet<String>>,
    raid_indexed: HashMap<String, RaidIndexEntry>,
    by_raid_boss: HashMap<u64, (f64, HashSet<String>)>,
    skipped_writes: HashMap<String, u64>,
    skipped_order: Vec<String>,
    skipped_logged_at: f64,
}

impl PartyIndexState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.accepted_stamps.clear();
        self.indexed.clear();
        self.by_leader.clear();
        self.by_objective_clan.clear();
        self.by_goal_key.clear();
        self.raid_indexed.clear();
        self.by_raid_boss.clear();
        self.cache_generation += 1;
    }

    fn drop_num_key(index: &mut HashMap<u64, HashSet<String>>, key: u64, party_id: &str) {
        if let Some(ids) = index.get_mut(&key) {
            ids.remove(party_id);
            if ids.is_empty() {
                index.remove(&key);
            }
        }
    }

    fn drop_str_key(index: &mut HashMap<String, HashSet<String>>, key: &str, party_id: &str) {
        if let Some(ids) = index.get_mut(key) {
            ids.remove(party_id);
            if ids.is_empty() {
                index.remove(key);
            }
        }
    }

    fn unindex(&mut self, party_id: &str) {
        if let Some(keys) = self.indexed.remove(party_id) {
            if keys.leader_key != 0 {
                Self::drop_num_key(&mut self.by_leader, keys.leader_key, party_id);
            }
            if keys.clan_key != 0 {
                Self::drop_num_key(&mut self.by_objective_clan, keys.clan_key, party_id);
            }
            if !keys.goal_key.is_empty() {
                Self::drop_str_key(&mut self.by_goal_key, &keys.goal_key, party_id);
            }
        }
    }

    fn index_active(&mut self, party_id: &str, leader_id: f64, clan_id: f64, goal_key: String) {
        let leader_key = if is_truthy_js_num(leader_id) {
            f64_key(leader_id)
        } else {
            0
        };
        let clan_key = if is_truthy_js_num(clan_id) {
            f64_key(clan_id)
        } else {
            0
        };
        if leader_key != 0 {
            self.by_leader
                .entry(leader_key)
                .or_default()
                .insert(party_id.to_string());
        }
        if clan_key != 0 {
            self.by_objective_clan
                .entry(clan_key)
                .or_default()
                .insert(party_id.to_string());
        }
        if !goal_key.is_empty() {
            self.by_goal_key
                .entry(goal_key.clone())
                .or_default()
                .insert(party_id.to_string());
        }
        self.indexed.insert(
            party_id.to_string(),
            ActiveIndexEntry {
                leader_key,
                clan_key,
                goal_key,
                order: self.cache_generation,
            },
        );
    }

    fn index_raid(&mut self, party_id: &str, status: &str, raid_boss_key: f64) -> (bool, f64) {
        let previous = self.raid_indexed.remove(party_id);
        if let Some(prev) = &previous {
            if let Some((_, ids)) = self.by_raid_boss.get_mut(&prev.boss_bits) {
                ids.remove(party_id);
                if ids.is_empty() {
                    self.by_raid_boss.remove(&prev.boss_bits);
                }
            }
        }
        if !is_live_status(status) || !(raid_boss_key > 0.0) {
            return (false, 0.0);
        }
        let boss_bits = f64_key(raid_boss_key);
        let entry = self
            .by_raid_boss
            .entry(boss_bits)
            .or_insert_with(|| (raid_boss_key, HashSet::new()));
        entry.1.insert(party_id.to_string());
        self.raid_indexed.insert(
            party_id.to_string(),
            RaidIndexEntry {
                boss_key: raid_boss_key,
                boss_bits,
                status: status.to_string(),
                order: self.cache_generation,
            },
        );
        let changed = match previous {
            None => true,
            Some(prev) => prev.boss_key != raid_boss_key,
        };
        (changed, raid_boss_key)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn accept(
        &mut self,
        party_id: String,
        status: &str,
        leader_id: f64,
        clan_id: f64,
        goal_key: String,
        raid_boss_key: f64,
        stamp: u32,
        has_current: bool,
    ) -> AcceptOutcome {
        let live_status = is_live_status(status);
        if has_current && self.accepted_stamps.get(&party_id) == Some(&stamp) {
            return AcceptOutcome {
                unchanged: true,
                raid_boss_changed: false,
                boss_key: 0.0,
                live_status,
            };
        }
        self.accepted_stamps.insert(party_id.clone(), stamp);
        self.cache_generation += 1;
        self.unindex(&party_id);
        if status == "active" {
            self.index_active(&party_id, leader_id, clan_id, goal_key);
        }
        let (raid_boss_changed, boss_key) = self.index_raid(&party_id, status, raid_boss_key);
        if !live_status {
            self.accepted_stamps.remove(&party_id);
        }
        AcceptOutcome {
            unchanged: false,
            raid_boss_changed,
            boss_key,
            live_status,
        }
    }

    pub fn update_stamp(&mut self, party_id: String, stamp: u32) {
        self.accepted_stamps.insert(party_id, stamp);
    }

    fn sort_active_ids<'a, I>(&self, ids: I) -> Vec<String>
    where
        I: IntoIterator<Item = &'a str>,
    {
        let mut matched: Vec<(u64, String)> = ids
            .into_iter()
            .filter_map(|id| self.indexed.get(id).map(|e| (e.order, id.to_string())))
            .collect();
        if matched.len() > 1 {
            matched.sort_by(|a, b| a.0.cmp(&b.0));
        }
        matched.into_iter().map(|(_, id)| id).collect()
    }

    pub fn active_by_leaders(&self, leader_ids: &[f64]) -> Vec<String> {
        let mut ids: HashSet<&str> = HashSet::new();
        for &lid in leader_ids {
            if !is_truthy_js_num(lid) {
                continue;
            }
            if let Some(set) = self.by_leader.get(&f64_key(lid)) {
                for id in set {
                    ids.insert(id.as_str());
                }
            }
        }
        self.sort_active_ids(ids)
    }

    pub fn active_by_objective_clan(&self, clan_id: f64) -> Vec<String> {
        if !is_truthy_js_num(clan_id) {
            return Vec::new();
        }
        match self.by_objective_clan.get(&f64_key(clan_id)) {
            Some(set) => self.sort_active_ids(set.iter().map(String::as_str)),
            None => Vec::new(),
        }
    }

    pub fn active_by_goal_key(&self, goal_key: &str) -> Vec<String> {
        if goal_key.is_empty() {
            return Vec::new();
        }
        match self.by_goal_key.get(goal_key) {
            Some(set) => self.sort_active_ids(set.iter().map(String::as_str)),
            None => Vec::new(),
        }
    }

    pub fn active_by_ids(&self, party_ids: &[String]) -> Vec<String> {
        let mut unique: HashSet<&str> = HashSet::with_capacity(party_ids.len());
        for id in party_ids {
            unique.insert(id.as_str());
        }
        self.sort_active_ids(unique)
    }

    pub fn raid_competitors(
        &self,
        boss_key: f64,
        status: &str,
        except_party_id: Option<&str>,
    ) -> Vec<String> {
        if boss_key.is_nan() || !(boss_key > 0.0) {
            return Vec::new();
        }
        let Some((_, ids)) = self.by_raid_boss.get(&f64_key(boss_key)) else {
            return Vec::new();
        };
        let mut matched: Vec<(u64, String)> = ids
            .iter()
            .filter_map(|id| {
                if except_party_id == Some(id.as_str()) {
                    return None;
                }
                let entry = self.raid_indexed.get(id)?;
                if entry.status == status {
                    Some((entry.order, id.clone()))
                } else {
                    None
                }
            })
            .collect();
        if matched.len() > 1 {
            matched.sort_by(|a, b| a.0.cmp(&b.0));
        }
        matched.into_iter().map(|(_, id)| id).collect()
    }

    pub fn raid_boss_keys(&self) -> Vec<f64> {
        self.by_raid_boss.values().map(|(k, _)| *k).collect()
    }

    pub fn record_skipped_write(&mut self, reason: String, now_ms: f64) -> Option<String> {
        if !self.skipped_writes.contains_key(&reason) {
            self.skipped_order.push(reason.clone());
        }
        *self.skipped_writes.entry(reason).or_insert(0) += 1;
        if now_ms - self.skipped_logged_at < 60_000.0 {
            return None;
        }
        self.skipped_logged_at = now_ms;
        let parts: Vec<String> = self
            .skipped_order
            .iter()
            .filter_map(|k| self.skipped_writes.get(k).map(|c| format!("{k}:{c}")))
            .collect();
        Some(parts.join("|"))
    }
}

// ===========================================================================
// 2. PersistentStateRetention Kernel
// ===========================================================================

pub const DAY_MS: f64 = 24.0 * 60.0 * 60.0 * 1000.0;
pub const WALK_ROWS: u32 = 2048;
pub const GROUP_WINDOW_ROWS: u32 = 1024;
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

pub const DEFAULT_BATCH_SIZE: f64 = 64.0;
pub const DEFAULT_ACTIVITY_RETENTION_MS: f64 = 30.0 * DAY_MS;
pub const DEFAULT_ACTIVITY_ROWS_PER_PAIR: f64 = 128.0;
pub const DEFAULT_ACTIVITY_MAX_ROWS: f64 = 100_000.0;
pub const DEFAULT_AUDIT_RETENTION_MS: f64 = 30.0 * DAY_MS;
pub const DEFAULT_TOOL_OUTCOME_MAX_ROWS: f64 = 50_000.0;
pub const DEFAULT_LLM_TURN_MAX_ROWS: f64 = 50_000.0;
pub const DEFAULT_STALE_LLM_TURN_MS: f64 = 7.0 * DAY_MS;
pub const DEFAULT_COMPACTED_CONVERSATION_RETENTION_MS: f64 = DAY_MS;
pub const DEFAULT_CONVERSATION_MAX_UNCOMPACTED_ROWS: f64 = 512.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RetentionOptionsInput {
    pub timestamp: f64,
    pub batch_size: f64,
    pub activity_retention_ms: f64,
    pub activity_rows_per_pair: f64,
    pub activity_max_rows: f64,
    pub audit_retention_ms: f64,
    pub tool_outcome_max_rows: f64,
    pub llm_turn_max_rows: f64,
    pub stale_llm_turn_ms: f64,
    pub compacted_conversation_retention_ms: f64,
    pub conversation_max_uncompacted_rows: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RetentionOptions {
    pub timestamp: f64,
    pub batch_size: f64,
    pub activity_retention_ms: f64,
    pub activity_rows_per_pair: f64,
    pub activity_max_rows: f64,
    pub audit_retention_ms: f64,
    pub tool_outcome_max_rows: f64,
    pub llm_turn_max_rows: f64,
    pub stale_llm_turn_ms: f64,
    pub compacted_conversation_retention_ms: f64,
    pub conversation_max_uncompacted_rows: f64,
}

#[inline]
pub fn bounded_integer(value: f64, fallback: f64, minimum: f64, maximum: f64) -> f64 {
    if !value.is_finite() {
        return fallback;
    }
    value.floor().min(maximum).max(minimum)
}

pub fn normalize_retention_options(input: Option<&RetentionOptionsInput>, default_now: f64) -> RetentionOptions {
    let i = match input {
        Some(v) => *v,
        None => RetentionOptionsInput {
            timestamp: f64::NAN,
            batch_size: f64::NAN,
            activity_retention_ms: f64::NAN,
            activity_rows_per_pair: f64::NAN,
            activity_max_rows: f64::NAN,
            audit_retention_ms: f64::NAN,
            tool_outcome_max_rows: f64::NAN,
            llm_turn_max_rows: f64::NAN,
            stale_llm_turn_ms: f64::NAN,
            compacted_conversation_retention_ms: f64::NAN,
            conversation_max_uncompacted_rows: f64::NAN,
        },
    };
    RetentionOptions {
        timestamp: bounded_integer(i.timestamp, default_now, 0.0, MAX_SAFE_INTEGER),
        batch_size: bounded_integer(i.batch_size, DEFAULT_BATCH_SIZE, 1.0, 1000.0),
        activity_retention_ms: bounded_integer(
            i.activity_retention_ms,
            DEFAULT_ACTIVITY_RETENTION_MS,
            1.0,
            MAX_SAFE_INTEGER,
        ),
        activity_rows_per_pair: bounded_integer(
            i.activity_rows_per_pair,
            DEFAULT_ACTIVITY_ROWS_PER_PAIR,
            16.0,
            10000.0,
        ),
        activity_max_rows: bounded_integer(
            i.activity_max_rows,
            DEFAULT_ACTIVITY_MAX_ROWS,
            1000.0,
            MAX_SAFE_INTEGER,
        ),
        audit_retention_ms: bounded_integer(
            i.audit_retention_ms,
            DEFAULT_AUDIT_RETENTION_MS,
            1.0,
            MAX_SAFE_INTEGER,
        ),
        tool_outcome_max_rows: bounded_integer(
            i.tool_outcome_max_rows,
            DEFAULT_TOOL_OUTCOME_MAX_ROWS,
            1000.0,
            MAX_SAFE_INTEGER,
        ),
        llm_turn_max_rows: bounded_integer(
            i.llm_turn_max_rows,
            DEFAULT_LLM_TURN_MAX_ROWS,
            1000.0,
            MAX_SAFE_INTEGER,
        ),
        stale_llm_turn_ms: bounded_integer(
            i.stale_llm_turn_ms,
            DEFAULT_STALE_LLM_TURN_MS,
            1.0,
            MAX_SAFE_INTEGER,
        ),
        compacted_conversation_retention_ms: bounded_integer(
            i.compacted_conversation_retention_ms,
            DEFAULT_COMPACTED_CONVERSATION_RETENTION_MS,
            1.0,
            MAX_SAFE_INTEGER,
        ),
        conversation_max_uncompacted_rows: bounded_integer(
            i.conversation_max_uncompacted_rows,
            DEFAULT_CONVERSATION_MAX_UNCOMPACTED_ROWS,
            64.0,
            10000.0,
        ),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct GroupCursor {
    key: f64,
    sub: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct TableWalkState {
    cursor: f64,
    counted: f64,
    cutoff: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum CursorState {
    Group(GroupCursor),
    Table(TableWalkState),
}

#[derive(Clone, Debug)]
struct GroupCapSpec {
    table: &'static str,
    filter: Option<String>,
    key: &'static str,
    sub_key: Option<&'static str>,
    index_order: &'static str,
    partition: &'static str,
    rank_order: &'static str,
    columns: &'static str,
}

#[derive(Clone, Debug)]
struct TableCapSpec {
    table: &'static str,
    filter: Option<&'static str>,
}

#[derive(Clone, Debug)]
enum PolicyKind {
    Age { sql: &'static str },
    GroupCap(GroupCapSpec),
    TableCap(TableCapSpec),
}

#[derive(Clone, Debug)]
struct PolicyDef {
    name: &'static str,
    kind: PolicyKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RetentionStepResult {
    Query {
        token: u32,
        policy: String,
        sql: String,
        params: Vec<f64>,
        read: bool,
        tag: String,
    },
    Done {
        policy: String,
        rows_removed: f64,
        more: bool,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RetentionDbResult {
    pub affected_rows: f64,
    pub seen: f64,
    pub low_key: f64,
    pub high_key: f64,
    pub last_sub: Option<f64>,
    pub low: f64,
    pub high: f64,
    pub low_id: f64,
    pub hits: f64,
}

#[derive(Clone, Debug)]
enum StepPhase {
    AgeDelete,
    GroupSpanRead {
        keep_rows: f64,
        window_rows: f64,
        cursor: GroupCursor,
    },
    GroupDelete {
        window_rows: f64,
        cursor: GroupCursor,
        seen: f64,
        low_key: f64,
        high_key: f64,
        last_sub: Option<f64>,
    },
    TableDelete,
    TableBoundsRead {
        max_rows: f64,
    },
    TableWalkRead {
        max_rows: f64,
        walk: TableWalkState,
    },
}

#[derive(Clone, Debug)]
struct PendingStep {
    token: u32,
    policy_idx: usize,
    options: RetentionOptions,
    phase: StepPhase,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BatchOutcome {
    pub policy: String,
    pub rows_removed: f64,
    pub cycle_complete: bool,
    pub next_policy: String,
}

pub struct RetentionPlanner {
    policies: Vec<PolicyDef>,
    policy_index: usize,
    round_unfinished: bool,
    cursors: HashMap<String, CursorState>,
    next_token: u32,
    pending: Option<PendingStep>,
}

impl RetentionPlanner {
    pub fn new(combat_event_types: &[String]) -> Self {
        let quoted_types: Vec<String> = combat_event_types
            .iter()
            .map(|t| format!("'{t}'"))
            .collect();
        let activity_pair_filter = format!("eventType NOT IN ({})", quoted_types.join(", "));
        let policies = vec![
            PolicyDef {
                name: "conversation_compacted_age",
                kind: PolicyKind::Age {
                    sql: "DELETE FROM bot_conversation_messages
         WHERE id IN (
             SELECT id FROM bot_conversation_messages
             WHERE compacted = 1 AND createdAt < ?
             ORDER BY createdAt, id LIMIT ?
         )",
                },
            },
            PolicyDef {
                name: "conversation_uncompacted_cap",
                kind: PolicyKind::GroupCap(GroupCapSpec {
                    table: "bot_conversation_messages",
                    filter: Some("compacted = 0".to_string()),
                    key: "conversationId",
                    sub_key: None,
                    index_order: "conversationId, id DESC",
                    partition: "conversationId",
                    rank_order: "id DESC",
                    columns: "conversationId",
                }),
            },
            PolicyDef {
                name: "activity_age",
                kind: PolicyKind::Age {
                    sql: "DELETE FROM bot_activity_journal
         WHERE id IN (
             SELECT id FROM bot_activity_journal
             WHERE updatedAt < ?
             ORDER BY updatedAt, id LIMIT ?
         )",
                },
            },
            PolicyDef {
                name: "activity_pair_cap",
                kind: PolicyKind::GroupCap(GroupCapSpec {
                    table: "bot_activity_journal",
                    filter: Some(activity_pair_filter),
                    key: "botId",
                    sub_key: Some("playerId"),
                    index_order: "botId, playerId, updatedAt DESC, id DESC",
                    partition: "botId, playerId",
                    rank_order: "updatedAt DESC, id DESC",
                    columns: "botId, playerId, updatedAt",
                }),
            },
            PolicyDef {
                name: "activity_global_cap",
                kind: PolicyKind::TableCap(TableCapSpec {
                    table: "bot_activity_journal",
                    filter: None,
                }),
            },
            PolicyDef {
                name: "tool_outcome_age",
                kind: PolicyKind::Age {
                    sql: "DELETE FROM bot_tool_outcomes
         WHERE id IN (
             SELECT id FROM bot_tool_outcomes
             WHERE createdAt < ?
             ORDER BY createdAt, id LIMIT ?
         )",
                },
            },
            PolicyDef {
                name: "tool_outcome_cap",
                kind: PolicyKind::TableCap(TableCapSpec {
                    table: "bot_tool_outcomes",
                    filter: None,
                }),
            },
            PolicyDef {
                name: "llm_terminal_age",
                kind: PolicyKind::Age {
                    sql: "DELETE FROM bot_llm_turns
         WHERE id IN (
             SELECT id FROM bot_llm_turns
             WHERE state IN ('completed', 'failed')
               AND COALESCE(finishedAt, startedAt, 0) < ?
             LIMIT ?
         )",
                },
            },
            PolicyDef {
                name: "llm_terminal_cap",
                kind: PolicyKind::TableCap(TableCapSpec {
                    table: "bot_llm_turns",
                    filter: Some("state IN ('completed', 'failed')"),
                }),
            },
            PolicyDef {
                name: "llm_stale_active",
                kind: PolicyKind::Age {
                    sql: "DELETE FROM bot_llm_turns
         WHERE id IN (
             SELECT id FROM bot_llm_turns
             WHERE state IN ('queued', 'running') AND startedAt < ?
             LIMIT ?
         )",
                },
            },
        ];
        Self {
            policies,
            policy_index: 0,
            round_unfinished: false,
            cursors: HashMap::new(),
            next_token: 1,
            pending: None,
        }
    }

    pub fn policy_names(&self) -> Vec<String> {
        self.policies.iter().map(|p| p.name.to_string()).collect()
    }

    pub fn policy_index(&self) -> usize {
        self.policy_index
    }

    pub fn reset(&mut self) {
        self.policy_index = 0;
        self.round_unfinished = false;
        self.cursors.clear();
        self.pending = None;
    }

    fn alloc_token(&mut self) -> u32 {
        let token = self.next_token;
        self.next_token = self.next_token.wrapping_add(1).max(1);
        token
    }

    fn policy_keep_or_max(name: &str, options: &RetentionOptions) -> f64 {
        match name {
            "conversation_uncompacted_cap" => options.conversation_max_uncompacted_rows,
            "activity_pair_cap" => options.activity_rows_per_pair,
            "activity_global_cap" => options.activity_max_rows,
            "tool_outcome_cap" => options.tool_outcome_max_rows,
            "llm_terminal_cap" => options.llm_turn_max_rows,
            _ => 0.0,
        }
    }

    fn age_cutoff(name: &str, options: &RetentionOptions) -> f64 {
        match name {
            "conversation_compacted_age" => {
                options.timestamp - options.compacted_conversation_retention_ms
            }
            "activity_age" => options.timestamp - options.activity_retention_ms,
            "tool_outcome_age" | "llm_terminal_age" => {
                options.timestamp - options.audit_retention_ms
            }
            "llm_stale_active" => options.timestamp - options.stale_llm_turn_ms,
            _ => options.timestamp,
        }
    }

    fn group_window_sql(spec: &GroupCapSpec, cursor: GroupCursor) -> (String, Vec<f64>) {
        let where_prefix = match &spec.filter {
            Some(f) => format!("{f} AND "),
            None => String::new(),
        };
        let (sql_cond, params) = match cursor.sub {
            None => (format!("{where_prefix}{} > ?", spec.key), vec![cursor.key]),
            Some(sub) => (
                format!(
                    "{where_prefix}{} = ? AND {} >= ?",
                    spec.key,
                    spec.sub_key.unwrap_or("")
                ),
                vec![cursor.key, sub],
            ),
        };
        let window_sql = format!(
            "SELECT id, {} FROM {} WHERE {} ORDER BY {} LIMIT ?",
            spec.columns, spec.table, sql_cond, spec.index_order
        );
        (window_sql, params)
    }

    fn table_walk_query(
        spec: &TableCapSpec,
        walk: TableWalkState,
        max_rows: f64,
    ) -> (String, Vec<f64>) {
        let hit = spec.filter.unwrap_or("1");
        let sql = format!(
            "SELECT MIN(id) AS lowId, COUNT(*) AS seen, SUM(hit) AS hits
                 FROM (SELECT id, ({hit}) AS hit FROM {} WHERE id < ? ORDER BY id DESC LIMIT ?)",
            spec.table
        );
        let limit = (WALK_ROWS as f64).min(max_rows - walk.counted);
        (sql, vec![walk.cursor, limit])
    }

    pub fn begin_policy(
        &mut self,
        name: &str,
        options: RetentionOptions,
    ) -> Result<RetentionStepResult, String> {
        let idx = self
            .policies
            .iter()
            .position(|p| p.name == name)
            .ok_or_else(|| format!("unknown_retention_policy:{name}"))?;
        self.begin_policy_idx(idx, options)
    }

    pub fn begin_next_batch(&mut self, options: RetentionOptions) -> RetentionStepResult {
        let idx = self.policy_index % self.policies.len();
        self.begin_policy_idx(idx, options)
            .expect("policy_index is always valid")
    }

    fn begin_policy_idx(
        &mut self,
        idx: usize,
        options: RetentionOptions,
    ) -> Result<RetentionStepResult, String> {
        let policy = self.policies[idx].clone();
        let name = policy.name;
        let tag = format!("state-retention:{name}");
        let token = self.alloc_token();

        match &policy.kind {
            PolicyKind::Age { sql } => {
                let cutoff = Self::age_cutoff(name, &options);
                self.pending = Some(PendingStep {
                    token,
                    policy_idx: idx,
                    options,
                    phase: StepPhase::AgeDelete,
                });
                Ok(RetentionStepResult::Query {
                    token,
                    policy: name.to_string(),
                    sql: (*sql).to_string(),
                    params: vec![cutoff, options.batch_size],
                    read: false,
                    tag,
                })
            }
            PolicyKind::GroupCap(spec) => {
                let keep_rows = Self::policy_keep_or_max(name, &options);
                let window_rows = (GROUP_WINDOW_ROWS as f64).max(keep_rows + options.batch_size);
                let cursor = match self.cursors.get(name) {
                    Some(CursorState::Group(c)) => *c,
                    _ => GroupCursor {
                        key: -1.0,
                        sub: None,
                    },
                };
                let (window_sql, mut params) = Self::group_window_sql(spec, cursor);
                params.push(window_rows);
                let last_sub = match spec.sub_key {
                    Some(sk) => format!(
                        "(SELECT {sk} FROM span ORDER BY {} DESC, {sk} DESC LIMIT 1)",
                        spec.key
                    ),
                    None => "NULL".to_string(),
                };
                let sql = format!(
                    "WITH span AS MATERIALIZED ({window_sql})
                 SELECT MIN({k}) AS lowKey, MAX({k}) AS highKey, COUNT(*) AS seen, {last_sub} AS lastSub FROM span",
                    k = spec.key
                );
                self.pending = Some(PendingStep {
                    token,
                    policy_idx: idx,
                    options,
                    phase: StepPhase::GroupSpanRead {
                        keep_rows,
                        window_rows,
                        cursor,
                    },
                });
                Ok(RetentionStepResult::Query {
                    token,
                    policy: name.to_string(),
                    sql,
                    params,
                    read: true,
                    tag,
                })
            }
            PolicyKind::TableCap(spec) => {
                let max_rows = Self::policy_keep_or_max(name, &options);
                if let Some(CursorState::Table(walk)) = self.cursors.get(name).copied() {
                    if is_truthy_js_num(walk.cutoff) {
                        let filter_and = match spec.filter {
                            Some(f) => format!("{f} AND "),
                            None => String::new(),
                        };
                        let order_by = if spec.filter.is_some() {
                            ""
                        } else {
                            " ORDER BY id"
                        };
                        let sql = format!(
                            "DELETE FROM {t} WHERE id IN (
                         SELECT id FROM {t} WHERE {filter_and}id < ?{order_by} LIMIT ?
                     )",
                            t = spec.table
                        );
                        self.pending = Some(PendingStep {
                            token,
                            policy_idx: idx,
                            options,
                            phase: StepPhase::TableDelete,
                        });
                        return Ok(RetentionStepResult::Query {
                            token,
                            policy: name.to_string(),
                            sql,
                            params: vec![walk.cutoff, options.batch_size],
                            read: false,
                            tag,
                        });
                    }
                    let (sql, params) = Self::table_walk_query(spec, walk, max_rows);
                    self.pending = Some(PendingStep {
                        token,
                        policy_idx: idx,
                        options,
                        phase: StepPhase::TableWalkRead { max_rows, walk },
                    });
                    return Ok(RetentionStepResult::Query {
                        token,
                        policy: name.to_string(),
                        sql,
                        params,
                        read: false,
                        tag,
                    });
                }

                let sql = format!(
                    "SELECT (SELECT MIN(id) FROM {t}) AS low, (SELECT MAX(id) FROM {t}) AS high",
                    t = spec.table
                );
                self.pending = Some(PendingStep {
                    token,
                    policy_idx: idx,
                    options,
                    phase: StepPhase::TableBoundsRead { max_rows },
                });
                Ok(RetentionStepResult::Query {
                    token,
                    policy: name.to_string(),
                    sql,
                    params: Vec::new(),
                    read: false,
                    tag,
                })
            }
        }
    }

    fn finish_group_cap(
        &mut self,
        name: &str,
        spec: &GroupCapSpec,
        cursor: GroupCursor,
        window_rows: f64,
        batch_size: f64,
        seen: f64,
        low_key: f64,
        high_key: f64,
        last_sub: Option<f64>,
        rows_removed: f64,
    ) -> RetentionStepResult {
        if rows_removed >= batch_size {
            return RetentionStepResult::Done {
                policy: name.to_string(),
                rows_removed,
                more: true,
            };
        }
        if seen < window_rows {
            if cursor.sub.is_some() {
                self.cursors.insert(
                    name.to_string(),
                    CursorState::Group(GroupCursor {
                        key: cursor.key,
                        sub: None,
                    }),
                );
                return RetentionStepResult::Done {
                    policy: name.to_string(),
                    rows_removed,
                    more: true,
                };
            }
            self.cursors.remove(name);
            return RetentionStepResult::Done {
                policy: name.to_string(),
                rows_removed,
                more: false,
            };
        }
        let next_cursor = if high_key > low_key {
            GroupCursor {
                key: high_key - 1.0,
                sub: None,
            }
        } else if spec.sub_key.is_some() && last_sub.is_some() && last_sub != cursor.sub {
            GroupCursor {
                key: high_key,
                sub: last_sub,
            }
        } else {
            GroupCursor {
                key: high_key,
                sub: None,
            }
        };
        self.cursors
            .insert(name.to_string(), CursorState::Group(next_cursor));
        RetentionStepResult::Done {
            policy: name.to_string(),
            rows_removed,
            more: true,
        }
    }

    pub fn advance(
        &mut self,
        token: u32,
        db_res: RetentionDbResult,
    ) -> Result<RetentionStepResult, String> {
        let pending = self
            .pending
            .take()
            .ok_or_else(|| "no_pending_retention_step".to_string())?;
        if pending.token != token {
            self.pending = Some(pending);
            return Err("invalid_retention_step_token".to_string());
        }
        let idx = pending.policy_idx;
        let options = pending.options;
        let policy = self.policies[idx].clone();
        let name = policy.name;
        let tag = format!("state-retention:{name}");

        match pending.phase {
            StepPhase::AgeDelete => {
                let rows_removed = num_or_zero(db_res.affected_rows).max(0.0);
                Ok(RetentionStepResult::Done {
                    policy: name.to_string(),
                    rows_removed,
                    more: false,
                })
            }
            StepPhase::GroupSpanRead {
                keep_rows,
                window_rows,
                cursor,
            } => {
                let spec = match &policy.kind {
                    PolicyKind::GroupCap(s) => s,
                    _ => return Err("invalid_policy_phase".to_string()),
                };
                let seen = num_or_zero(db_res.seen);
                if seen > keep_rows {
                    let (window_sql, mut params) = Self::group_window_sql(spec, cursor);
                    params.push(window_rows);
                    params.push(keep_rows);
                    params.push(options.batch_size);
                    let sql = format!(
                        "DELETE FROM {t} WHERE id IN (
                         SELECT id FROM (
                             SELECT id, ROW_NUMBER() OVER (PARTITION BY {p} ORDER BY {r}) AS position
                             FROM ({window_sql})
                         ) WHERE position > ? LIMIT ?
                     )",
                        t = spec.table,
                        p = spec.partition,
                        r = spec.rank_order
                    );
                    let next_token = self.alloc_token();
                    self.pending = Some(PendingStep {
                        token: next_token,
                        policy_idx: idx,
                        options,
                        phase: StepPhase::GroupDelete {
                            window_rows,
                            cursor,
                            seen,
                            low_key: db_res.low_key,
                            high_key: db_res.high_key,
                            last_sub: db_res.last_sub,
                        },
                    });
                    return Ok(RetentionStepResult::Query {
                        token: next_token,
                        policy: name.to_string(),
                        sql,
                        params,
                        read: false,
                        tag,
                    });
                }
                Ok(self.finish_group_cap(
                    name,
                    spec,
                    cursor,
                    window_rows,
                    options.batch_size,
                    seen,
                    db_res.low_key,
                    db_res.high_key,
                    db_res.last_sub,
                    0.0,
                ))
            }
            StepPhase::GroupDelete {
                window_rows,
                cursor,
                seen,
                low_key,
                high_key,
                last_sub,
            } => {
                let spec = match &policy.kind {
                    PolicyKind::GroupCap(s) => s,
                    _ => return Err("invalid_policy_phase".to_string()),
                };
                let rows_removed = num_or_zero(db_res.affected_rows).max(0.0);
                Ok(self.finish_group_cap(
                    name,
                    spec,
                    cursor,
                    window_rows,
                    options.batch_size,
                    seen,
                    low_key,
                    high_key,
                    last_sub,
                    rows_removed,
                ))
            }
            StepPhase::TableDelete => {
                let rows_removed = num_or_zero(db_res.affected_rows).max(0.0);
                if rows_removed < options.batch_size {
                    self.cursors.remove(name);
                }
                Ok(RetentionStepResult::Done {
                    policy: name.to_string(),
                    rows_removed,
                    more: rows_removed >= options.batch_size,
                })
            }
            StepPhase::TableBoundsRead { max_rows } => {
                let spec = match &policy.kind {
                    PolicyKind::TableCap(s) => s,
                    _ => return Err("invalid_policy_phase".to_string()),
                };
                let low = num_or_zero(db_res.low);
                let high = num_or_zero(db_res.high);
                if !is_truthy_js_num(high) || (high - low + 1.0) <= max_rows {
                    return Ok(RetentionStepResult::Done {
                        policy: name.to_string(),
                        rows_removed: 0.0,
                        more: false,
                    });
                }
                let walk = TableWalkState {
                    cursor: high + 1.0,
                    counted: 0.0,
                    cutoff: 0.0,
                };
                let (sql, params) = Self::table_walk_query(spec, walk, max_rows);
                let next_token = self.alloc_token();
                self.pending = Some(PendingStep {
                    token: next_token,
                    policy_idx: idx,
                    options,
                    phase: StepPhase::TableWalkRead { max_rows, walk },
                });
                Ok(RetentionStepResult::Query {
                    token: next_token,
                    policy: name.to_string(),
                    sql,
                    params,
                    read: false,
                    tag,
                })
            }
            StepPhase::TableWalkRead { max_rows, walk } => {
                if !is_truthy_js_num(db_res.seen) {
                    self.cursors.remove(name);
                    return Ok(RetentionStepResult::Done {
                        policy: name.to_string(),
                        rows_removed: 0.0,
                        more: false,
                    });
                }
                let counted = walk.counted + num_or_zero(db_res.hits);
                let cutoff = if counted >= max_rows {
                    db_res.low_id
                } else {
                    0.0
                };
                self.cursors.insert(
                    name.to_string(),
                    CursorState::Table(TableWalkState {
                        cursor: db_res.low_id,
                        counted,
                        cutoff,
                    }),
                );
                Ok(RetentionStepResult::Done {
                    policy: name.to_string(),
                    rows_removed: 0.0,
                    more: true,
                })
            }
        }
    }

    pub fn finish_next_batch(&mut self, rows_removed: f64, more: bool) -> BatchOutcome {
        let len = self.policies.len();
        let index = self.policy_index % len;
        let policy_name = self.policies[index].name.to_string();
        if more {
            self.round_unfinished = true;
        }
        self.policy_index = (index + 1) % len;
        let round_ended = self.policy_index == 0;
        let cycle_complete = round_ended && !self.round_unfinished;
        if round_ended {
            self.round_unfinished = false;
        }
        BatchOutcome {
            policy: policy_name,
            rows_removed,
            cycle_complete,
            next_policy: self.policies[self.policy_index].name.to_string(),
        }
    }
}

// ===========================================================================
// 3. PopulationStatus Formatting & Summary Rollup Kernel
// ===========================================================================

pub const NEAR_FACTS: [&str; 8] = [
    "bag",
    "equip",
    "level",
    "death",
    "revive",
    "near_spot",
    "near_left",
    "activated",
];

#[derive(Clone, Debug, PartialEq)]
pub struct KvNum {
    pub key: String,
    pub val: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DoorEntry {
    pub caller: String,
    pub row: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LinkEntry {
    pub link: String,
    pub rebuilt: f64,
    pub kept: f64,
    pub mask_only: Option<f64>,
    pub key_only: Option<f64>,
    pub unjudged: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SoloWindowInput {
    pub hunt_ms: f64,
    pub steps: f64,
    pub rounds: f64,
    pub ended: Vec<KvNum>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SituationsSideInput {
    pub raised: Vec<KvNum>,
    pub woke: Vec<KvNum>,
    pub decided: Vec<DoorEntry>,
    pub unwoken: Vec<KvNum>,
    pub overflow: f64,
    pub search_present: bool,
    pub search_count: f64,
    pub search_ms: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DecisionTextInput {
    pub has_links: bool,
    pub links: Vec<LinkEntry>,
    pub node_cap_builds: Option<f64>,
    pub asks_past_depth: f64,
    pub source_shot_flips: f64,
    pub quiet_gear_builds: f64,
    pub has_doors: bool,
    pub build_doors: Vec<DoorEntry>,
    pub rejections: Vec<KvNum>,
    pub has_worker_situations: bool,
    pub worker_situations: SituationsSideInput,
    pub main_situations: SituationsSideInput,
    pub solo_window: Option<SoloWindowInput>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WorkerBusyInput {
    pub active_ms: f64,
    pub idle_ms: f64,
    pub max_elu: f64,
    pub lag_ms: f64,
    pub has_due: bool,
    pub due_p50_ms: f64,
    pub due_p99_ms: f64,
    pub due_max_ms: f64,
    pub due_max_bot_id: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SwallowedInput {
    pub counts: Vec<f64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PathPoolInput {
    pub started: bool,
    pub workers: f64,
    pub size: f64,
    pub crashes: f64,
    pub respawns: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PacketRefusedInput {
    pub inbound: f64,
    pub outbound: f64,
    pub unterminated: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NpcHateInput {
    pub out_of_reach: f64,
    pub no_path: f64,
    pub idle_with_hate: f64,
    pub attack_timeout: f64,
    pub unseen: f64,
    pub blocked: f64,
    pub kept_swings: f64,
    pub lost_view: f64,
    pub spoil_no_list: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GoalTextInput {
    pub queue_overdue: f64,
    pub queue_due: f64,
    pub queue_oldest_age_ms: f64,
    pub checkpoints_refused: f64,
    pub steps_refused: f64,
    pub fault_backoff: f64,
    pub fault_quarantined: f64,
    pub worker_faults: f64,
    pub swallowed_counts: Vec<f64>,
    pub command_db_errors: f64,
    pub path_pool: PathPoolInput,
    pub packet_refused: PacketRefusedInput,
    pub clan_restarts: f64,
    pub worker_busy: WorkerBusyInput,
    pub main_elu_utilization: f64,
    pub worker_heap_after_gc: f64,
    pub worker_heap_after_gc_max10: f64,
    pub step_lead_ms: f64,
    pub pvp_live: f64,
    pub pvp_steps: f64,
    pub pvp_ms: f64,
    pub pvp_left: f64,
    pub geo_loaded_bytes: f64,
    pub geo_loaded_regions: f64,
    pub geo_attached_bytes: f64,
    pub worker_geo_attached_bytes: f64,
    pub geo_raw_regions: f64,
    pub geo_index_only_regions: f64,
    pub geo_height_file_reads: f64,
    pub worker_geo_height_file_reads: f64,
    pub npc_hate: NpcHateInput,
    pub decision: DecisionTextInput,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NearTextInput {
    pub near_facts: Vec<KvNum>,
    pub accepted: f64,
    pub refused: f64,
    pub dropped: f64,
    pub lines_stale: f64,
    pub near_overflow: f64,
}

fn format_top(rows: &[KvNum]) -> String {
    let mut sorted: Vec<(&str, f64)> = rows.iter().map(|r| (r.key.as_str(), r.val)).collect();
    sorted.sort_by(|a, b| f64_cmp_desc(a.1, b.1));
    let parts: Vec<String> = sorted
        .into_iter()
        .map(|(why, count)| format!("{why}:{}", fmt_js_num(count)))
        .collect();
    parts.join(",")
}

fn format_kv_pipe(rows: &[KvNum], empty_fallback: &str) -> String {
    if rows.is_empty() {
        return empty_fallback.to_string();
    }
    let parts: Vec<String> = rows
        .iter()
        .map(|r| format!("{}:{}", r.key, fmt_js_num(r.val)))
        .collect();
    parts.join("|")
}

pub fn format_near_text(input: &NearTextInput) -> String {
    let mut fact_map: HashMap<&str, f64> = HashMap::with_capacity(input.near_facts.len());
    let mut raises = 0.0;
    for entry in &input.near_facts {
        fact_map.insert(entry.key.as_str(), entry.val);
        if !NEAR_FACTS.contains(&entry.key.as_str()) {
            raises += entry.val;
        }
    }
    let facts: Vec<String> = NEAR_FACTS
        .iter()
        .map(|r| fmt_js_num(fact_map.get(r).copied().unwrap_or(0.0)))
        .collect();
    let mut out = format!(
        "nearFacts={} nearRaises={} nearDecisions={}/{}/{}/{}",
        facts.join("/"),
        fmt_js_num(raises),
        fmt_js_num(num_or_zero(input.accepted)),
        fmt_js_num(num_or_zero(input.refused)),
        fmt_js_num(num_or_zero(input.dropped)),
        fmt_js_num(num_or_zero(input.lines_stale)),
    );
    if is_truthy_js_num(input.near_overflow) {
        let _ = write!(out, " nearRaiseOver={}", fmt_js_num(input.near_overflow));
    }
    out
}

pub fn format_worker_busy_text(busy: &WorkerBusyInput) -> String {
    let due = if busy.has_due {
        let bot_suffix = if is_truthy_js_num(busy.due_max_bot_id) {
            format!("@{}", fmt_js_num(busy.due_max_bot_id))
        } else {
            String::new()
        };
        format!(
            "{}/{}/{}ms{}",
            fmt_js_num(busy.due_p50_ms),
            fmt_js_num(busy.due_p99_ms),
            fmt_js_num(busy.due_max_ms),
            bot_suffix
        )
    } else {
        "-".to_string()
    };
    let ms = busy.active_ms + busy.idle_ms;
    if !(ms > 0.0) {
        return format!("workerElu=- workerEluMax=- workerLag=- workerDue={due}");
    }
    format!(
        "workerElu={} workerEluMax={} workerLag={}ms workerDue={due}",
        fmt_fixed(busy.active_ms / ms, 2),
        fmt_fixed(busy.max_elu, 2),
        fmt_round(busy.lag_ms),
    )
}

pub fn format_swallowed_text(counts: &[f64]) -> String {
    let total: f64 = counts.iter().copied().sum();
    format!("swallowed={}/{}", fmt_js_num(total), counts.len())
}

pub fn format_path_pool_text(paths: &PathPoolInput) -> String {
    let up = if paths.started {
        fmt_js_num(num_or_zero(paths.workers))
    } else {
        "-".to_string()
    };
    format!(
        "pathPool={}/{} pathCrashes={}/{}",
        up,
        fmt_js_num(num_or_zero(paths.size)),
        fmt_js_num(num_or_zero(paths.crashes)),
        fmt_js_num(num_or_zero(paths.respawns)),
    )
}

pub fn format_packet_refused_text(refused: &PacketRefusedInput) -> String {
    format!(
        "packetRefused={}/{}/{}",
        fmt_js_num(refused.inbound),
        fmt_js_num(refused.outbound),
        fmt_js_num(refused.unterminated),
    )
}

pub fn format_npc_hate_text(h: &NpcHateInput) -> String {
    format!(
        "npcHate={}o/{}n/{}i/{}t/{}h/{}b keptSwings={} lostView={} spoilNoList={}",
        fmt_js_num(h.out_of_reach),
        fmt_js_num(h.no_path),
        fmt_js_num(h.idle_with_hate),
        fmt_js_num(h.attack_timeout),
        fmt_js_num(h.unseen),
        fmt_js_num(h.blocked),
        fmt_js_num(h.kept_swings),
        fmt_js_num(h.lost_view),
        fmt_js_num(h.spoil_no_list),
    )
}

fn format_links_text(has_links: bool, links: &[LinkEntry]) -> String {
    if !has_links {
        return String::new();
    }
    let rows: Vec<String> = links
        .iter()
        .map(|r| {
            let mask_part = match (r.mask_only, r.key_only) {
                (Some(m), Some(k)) => format!(",mask{},key{}", fmt_js_num(m), fmt_js_num(k)),
                (Some(m), None) => format!(",mask{},keyundefined", fmt_js_num(m)),
                (None, _) => String::new(),
            };
            format!(
                "{}:{}/{}{},new{}",
                r.link,
                fmt_js_num(r.rebuilt),
                fmt_js_num(r.kept),
                mask_part,
                fmt_js_num(r.unjudged)
            )
        })
        .collect();
    format!(" links={}", rows.join(";"))
}

fn format_doors_text(has_doors: bool, doors: &[DoorEntry], rejections: &[KvNum]) -> String {
    if !has_doors {
        return String::new();
    }
    let entries: Vec<String> = doors
        .iter()
        .map(|d| {
            let vals: Vec<String> = d.row.iter().map(|&v| fmt_js_num(v)).collect();
            format!("{}:{}", d.caller, vals.join(":"))
        })
        .collect();
    format!(
        " doors={} rejected={}",
        entries.join(","),
        format_top(rejections)
    )
}

fn sum_kv(a: &[KvNum], b: &[KvNum]) -> Vec<KvNum> {
    let mut order: Vec<String> = Vec::with_capacity(a.len() + b.len());
    let mut map: HashMap<String, f64> = HashMap::with_capacity(a.len() + b.len());
    for item in a {
        if !map.contains_key(&item.key) {
            order.push(item.key.clone());
        }
        map.insert(item.key.clone(), item.val);
    }
    for item in b {
        if !map.contains_key(&item.key) {
            order.push(item.key.clone());
            map.insert(item.key.clone(), item.val);
        } else if let Some(cur) = map.get_mut(&item.key) {
            *cur += item.val;
        }
    }
    order
        .into_iter()
        .filter_map(|k| map.get(&k).map(|&val| KvNum { key: k, val }))
        .collect()
}

fn sum_doors(a: &[DoorEntry], b: &[DoorEntry]) -> Vec<DoorEntry> {
    let mut order: Vec<String> = Vec::with_capacity(a.len() + b.len());
    let mut map: HashMap<String, Vec<f64>> = HashMap::with_capacity(a.len() + b.len());
    for item in a {
        if !map.contains_key(&item.caller) {
            order.push(item.caller.clone());
        }
        map.insert(item.caller.clone(), item.row.clone());
    }
    for item in b {
        if !map.contains_key(&item.caller) {
            order.push(item.caller.clone());
            map.insert(item.caller.clone(), item.row.clone());
        } else if let Some(existing) = map.get_mut(&item.caller) {
            let mut next = Vec::with_capacity(item.row.len());
            for (idx, &v) in item.row.iter().enumerate() {
                next.push(v + existing.get(idx).copied().unwrap_or(0.0));
            }
            *existing = next;
        }
    }
    order
        .into_iter()
        .filter_map(|k| map.remove(&k).map(|row| DoorEntry { caller: k, row }))
        .collect()
}

pub fn format_situations_text(
    has_worker: bool,
    worker: &SituationsSideInput,
    main: &SituationsSideInput,
) -> String {
    if !has_worker {
        return String::new();
    }
    let raised = sum_kv(&worker.raised, &main.raised);
    let woke = sum_kv(&worker.woke, &main.woke);
    let decided_sum = sum_doors(&worker.decided, &main.decided);
    let unwoken_sum = sum_kv(&worker.unwoken, &main.unwoken);
    let overflow = num_or_zero(worker.overflow) + num_or_zero(main.overflow);

    let decided: Vec<String> = decided_sum
        .iter()
        .map(|d| {
            let v0 = d.row.first().copied().unwrap_or(0.0);
            let v1 = d.row.get(1).copied().unwrap_or(0.0);
            format!("{}:{}/{}", d.caller, fmt_js_num(v0), fmt_js_num(v1))
        })
        .collect();
    let mut unwoken_sorted: Vec<(&str, f64)> = unwoken_sum
        .iter()
        .map(|u| (u.key.as_str(), u.val))
        .collect();
    unwoken_sorted.sort_by(|a, b| f64_cmp_desc(a.1, b.1));
    let unwoken: Vec<String> = unwoken_sorted
        .into_iter()
        .map(|(key, n)| {
            let (prefix, rest) = match key.find(':') {
                Some(idx) => (&key[..idx], &key[idx + 1..]),
                None => {
                    let end = key.len().saturating_sub(1);
                    (&key[..end], key)
                }
            };
            format!("{prefix}:unwoken:{rest}:{}", fmt_js_num(n))
        })
        .collect();

    let mut joined_decided = Vec::with_capacity(decided.len() + unwoken.len());
    joined_decided.extend(decided);
    joined_decided.extend(unwoken);

    let mut out = format!(
        " situations=raised:{};woke:{};decided:{}",
        format_top(&raised),
        format_top(&woke),
        joined_decided.join(",")
    );
    if worker.search_present {
        let _ = write!(
            out,
            ";search:{}/{}ms",
            fmt_js_num(worker.search_count),
            fmt_round(worker.search_ms)
        );
    }
    if is_truthy_js_num(overflow) {
        let _ = write!(out, ";over:{}", fmt_js_num(overflow));
    }
    out
}

fn format_solo_window_text(w: Option<&SoloWindowInput>) -> String {
    let Some(w) = w else {
        return String::new();
    };
    let rate = if w.hunt_ms > 0.0 {
        fmt_fixed(3.6e6 * w.steps / w.hunt_ms, 1)
    } else {
        "-".to_string()
    };
    let ended_parts: Vec<String> = w
        .ended
        .iter()
        .map(|e| format!("{}:{}", e.key, fmt_js_num(e.val)))
        .collect();
    let ended = if ended_parts.is_empty() {
        "-".to_string()
    } else {
        ended_parts.join(",")
    };
    let rounds_per_step = if w.steps > 0.0 {
        fmt_fixed(w.rounds / w.steps, 1)
    } else {
        "-".to_string()
    };
    format!(" huntSteps={rate}/{rounds_per_step} windowEnd={ended}")
}

pub fn format_decision_text(input: &DecisionTextInput) -> String {
    let mut out = format_links_text(input.has_links, &input.links);
    if let Some(node_cap) = input.node_cap_builds {
        let _ = write!(
            out,
            " nodeCap={} asksDeep={} shotFlips={} quietGear={}",
            fmt_js_num(node_cap),
            fmt_js_num(input.asks_past_depth),
            fmt_js_num(input.source_shot_flips),
            fmt_js_num(input.quiet_gear_builds),
        );
    }
    out.push_str(&format_doors_text(
        input.has_doors,
        &input.build_doors,
        &input.rejections,
    ));
    out.push_str(&format_situations_text(
        input.has_worker_situations,
        &input.worker_situations,
        &input.main_situations,
    ));
    out.push_str(&format_solo_window_text(input.solo_window.as_ref()));
    out
}

pub fn format_goal_text(input: &GoalTextInput) -> String {
    format!(
        "coldDue={} coldDueAll={} coldDueAge={}s noCheckpoint={} stepsRefused={} botFaults={}/{}/{} {} commandDbErrors={} {} {} clanRestarts={} {} mainElu={} workerHeapGc={}/{}MB stepLead={}ms pvp={}/{}/{}ms/{} geo={}MB/{} geoViews={}+{}MB geoRaw={} geoIndexOnly={} geoHeightReads={}+{} {}{}",
        fmt_js_num(num_or_zero(input.queue_overdue)),
        fmt_js_num(num_or_zero(input.queue_due)),
        fmt_round(num_or_zero(input.queue_oldest_age_ms) / 1000.0),
        fmt_js_num(num_or_zero(input.checkpoints_refused)),
        fmt_js_num(num_or_zero(input.steps_refused)),
        fmt_js_num(num_or_zero(input.fault_backoff)),
        fmt_js_num(num_or_zero(input.fault_quarantined)),
        fmt_js_num(num_or_zero(input.worker_faults)),
        format_swallowed_text(&input.swallowed_counts),
        fmt_js_num(num_or_zero(input.command_db_errors)),
        format_path_pool_text(&input.path_pool),
        format_packet_refused_text(&input.packet_refused),
        fmt_js_num(num_or_zero(input.clan_restarts)),
        format_worker_busy_text(&input.worker_busy),
        fmt_fixed(input.main_elu_utilization, 2),
        mb_or_dash(input.worker_heap_after_gc),
        mb_or_dash(input.worker_heap_after_gc_max10),
        fmt_js_num(num_or_zero(input.step_lead_ms)),
        fmt_js_num(input.pvp_live),
        fmt_js_num(input.pvp_steps),
        fmt_js_num(input.pvp_ms),
        fmt_js_num(input.pvp_left),
        mb_or_dash(input.geo_loaded_bytes),
        fmt_js_num(input.geo_loaded_regions),
        mb_or_dash(input.geo_attached_bytes),
        mb_or_dash(input.worker_geo_attached_bytes),
        fmt_js_num(num_or_zero(input.geo_raw_regions)),
        fmt_js_num(num_or_zero(input.geo_index_only_regions)),
        fmt_js_num(num_or_zero(input.geo_height_file_reads)),
        fmt_js_num(num_or_zero(input.worker_geo_height_file_reads)),
        format_npc_hate_text(&input.npc_hate),
        format_decision_text(&input.decision),
    )
}

#[derive(Clone, Debug, PartialEq)]
pub struct FarmSpotSample {
    pub spot_id: String,
    pub present: f64,
    pub capacity: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OverBudgetOpEntry {
    pub operation: String,
    pub count: f64,
    pub max_ms: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DbOpStatEntry {
    pub operation: String,
    pub failures: f64,
    pub refusals: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GovernorJobEntry {
    pub job: String,
    pub admitted: f64,
    pub deferred: f64,
    pub completed: f64,
    pub overruns: f64,
    pub granted_ms: f64,
    pub actual_ms: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LodSubsystemEntry {
    pub name: String,
    pub count: f64,
    pub p95_ms: f64,
    pub items: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct QueueHeadInput {
    pub present: bool,
    pub kind: String,
    pub current: bool,
    pub overdue: bool,
    pub age_ms: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WorkerCachesInput {
    pub present: bool,
    pub memo: f64,
    pub best: f64,
    pub income: f64,
    pub bases: f64,
    pub cells: f64,
    pub memo_hits: f64,
    pub memo_misses: f64,
    pub memo_evictions: f64,
    pub income_evictions: f64,
    pub base_evictions: f64,
    pub resets: f64,
    pub best_hits: f64,
    pub best_misses: f64,
    pub income_hits: f64,
    pub income_misses: f64,
    pub kit_profiles: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SummaryBuildInput {
    // Counts
    pub hot: f64,
    pub warm: f64,
    pub cold: f64,
    pub parties: f64,
    pub persisted: f64,
    pub merchants: f64,
    pub cold_due_overdue: f64,
    pub cold_due_all: f64,
    pub cold_due_high_level: f64,
    pub cold_due_replans: f64,
    pub cold_due_oldest_age_ms: f64,
    pub party_req_total: f64,
    pub party_req_required: f64,
    pub party_req_preferred: f64,
    pub party_req_blocked: f64,
    pub party_req_max_age_ms: f64,
    pub party_required_reasons: Vec<KvNum>,
    // Market delta
    pub listings_opened: f64,
    pub speculative_listings: f64,
    pub buy_stores_opened: f64,
    pub purchases: f64,
    pub items_sold: f64,
    pub adena_traded: f64,
    pub dynamic_buyer_sales: f64,
    pub dynamic_buyer_items: f64,
    pub dynamic_buyer_adena: f64,
    pub static_buyer_sales: f64,
    pub static_buyer_items: f64,
    pub static_buyer_adena: f64,
    pub market_no_offer: f64,
    pub market_funding_short: f64,
    pub market_sold_out: f64,
    pub market_expired: f64,
    pub market_demand_closed: f64,
    pub market_demand_pruned_items: f64,
    // Metrics delta & resolve & scheduler & paths
    pub hot_ticks: f64,
    pub background_resolves: f64,
    pub party_resolves: f64,
    pub combat_actions: f64,
    pub skill_uses: f64,
    pub heals: f64,
    pub skipped_resolves: f64,
    pub skip_reasons: Vec<KvNum>,
    pub activations: f64,
    pub activation_refusals: f64,
    pub late_in_view_activations: f64,
    pub late_in_view_walkers: f64,
    pub refusal_reasons: Vec<KvNum>,
    pub cooldowns: f64,
    pub party_formations: f64,
    pub party_recruits: f64,
    pub party_dissolutions: f64,
    pub party_form_p95_ms: f64,
    pub assembly_events: f64,
    pub assembly_attempts: f64,
    pub assembly_meeting_cut: f64,
    pub party_form_budget_stops: f64,
    pub party_form_deferrals: f64,
    pub party_form_stages: Vec<KvNum>,
    pub db_flushes: f64,
    pub resolve_avg_ms: f64,
    pub resolve_p95_ms: f64,
    pub scheduler_mode: String,
    pub player_mode: String,
    pub real_players: f64,
    pub connecting_players: f64,
    pub companions: f64,
    pub scheduler_lag_ms: f64,
    pub background_deferrals: f64,
    pub slow_resolves: f64,
    pub actor_path_count: f64,
    pub actor_path_p95_ms: f64,
    pub actor_path_max_ms: f64,
    pub companion_path_count: f64,
    pub companion_path_p95_ms: f64,
    pub companion_path_max_ms: f64,
    pub path_workers: PathPoolInput,
    pub path_busy: f64,
    pub path_queue: f64,
    pub path_max_queue: f64,
    pub path_completed: f64,
    pub path_errors: f64,
    pub path_rejected: f64,
    pub path_stale: f64,
    pub path_companion_busy: f64,
    pub path_companion_queue: f64,
    pub packet_refused: PacketRefusedInput,
    pub swallowed_counts: Vec<f64>,
    pub raid_engagements: f64,
    pub raid_minions_alerted: f64,
    pub raid_refills: f64,
    pub raid_group_visits: f64,
    pub raid_removal_feeds: f64,
    pub raid_bosses: f64,
    pub raid_minions: f64,
    pub raid_rebuilds: f64,
    pub raid_objects_scanned: f64,
    pub npc_decay_scheduled: f64,
    pub npc_decay_expired: f64,
    pub npc_decay_retries: f64,
    pub npc_decay_discarded: f64,
    pub npc_hate: NpcHateInput,
    pub heap_used_bytes: f64,
    pub lag_ms: f64,
    pub sustained_lag_ms: f64,
    pub max_lag_ms: f64,
    // Money packet & improvements & buff sales & floor & lod
    pub money_packet_missing_total: f64,
    pub last_money_packet_missing: f64,
    pub cold_buff_offers: f64,
    pub cold_buff_sold: f64,
    pub cold_buff_dropped: f64,
    pub improvement_deferred: f64,
    pub improvement_retired: f64,
    pub plan_deferred: f64,
    pub floor_candidates: f64,
    pub floor_accepted: f64,
    pub floor_rejected: f64,
    pub floor_geo_checks: f64,
    pub floor_cache_hits: f64,
    pub floor_budget_deferred: f64,
    pub floor_p95_ms: f64,
    pub floor_reasons: Vec<KvNum>,
    pub lod_full: f64,
    pub lod_visible: f64,
    pub lod_preload: f64,
    pub lod_full_ticks: f64,
    pub lod_visible_ticks: f64,
    pub lod_preload_ticks: f64,
    pub lod_deferrals: f64,
    pub lod_promotions: f64,
    pub lod_tick_p95_ms: f64,
    pub lod_status_p95_ms: f64,
    pub lod_packet_broadcasts: f64,
    pub lod_packet_skips: f64,
    pub lod_packet_recipients: f64,
    pub lod_subsystems: Vec<LodSubsystemEntry>,
    pub clan_finance_ms: f64,
    pub safety_repairs: Vec<f64>,
    pub board_review_wakeups: f64,
    // Hot dispatch
    pub hot_dispatch_depth: f64,
    pub hot_dispatch_urgent_depth: f64,
    pub hot_dispatch_max_depth: f64,
    pub hot_dispatch_enqueued: f64,
    pub hot_dispatch_completed: f64,
    pub hot_dispatch_coalesced: f64,
    pub hot_dispatch_canceled: f64,
    pub hot_dispatch_errors: f64,
    pub hot_dispatch_wait_p95_ms: f64,
    pub hot_dispatch_wait_max_ms: f64,
    pub hot_dispatch_run_p95_ms: f64,
    pub hot_dispatch_run_max_ms: f64,
    // Cold owner & farm & db & checkpoint & state retention
    pub cold_owner_committed: f64,
    pub cold_owner_rejected: f64,
    pub cold_owner_errors: f64,
    pub cold_owner_legacy_deferred: f64,
    pub legacy_ownership_conflicts: f64,
    pub cold_owner_legacy_reasons: Vec<KvNum>,
    pub cold_owner_reject_reasons: Vec<KvNum>,
    pub cold_owner_commit_p95_ms: f64,
    pub cold_owner_handoffs: f64,
    pub farm_spots: Vec<FarmSpotSample>,
    pub db_pending: f64,
    pub db_max_pending: f64,
    pub db_snapshots: f64,
    pub db_failures: f64,
    pub db_refusals: f64,
    pub db_ops: Vec<DbOpStatEntry>,
    pub db_over_budget: Vec<OverBudgetOpEntry>,
    pub cold_owner_db_busy: f64,
    pub checkpoint_ready: bool,
    pub checkpoint_started: bool,
    pub checkpoint_in_flight: bool,
    pub checkpoint_completed: f64,
    pub checkpoint_skipped: f64,
    pub checkpoint_busy: f64,
    pub checkpoint_errors: f64,
    pub checkpoint_p95_ms: f64,
    pub checkpoint_frames: f64,
    pub checkpoint_log_frames: f64,
    pub checkpoint_checkpointed_frames: f64,
    pub checkpoint_after_bytes: f64,
    pub checkpoint_resets: f64,
    pub checkpoint_reset_busy: f64,
    pub checkpoint_reset_errors: f64,
    pub checkpoint_restarts: f64,
    pub state_retention_runs: f64,
    pub state_retention_rows: f64,
    pub state_retention_policy: String,
    pub state_retention_next_policy: String,
    pub state_retention_p95_ms: f64,
    pub state_retention_policy_rows: Vec<KvNum>,
    pub maintenance_refusals: Vec<KvNum>,
    pub state_retention_errors: f64,
    pub state_retention_overruns: f64,
    // Clan sim
    pub clan_founder_created: f64,
    pub clan_existing_joins: f64,
    pub clan_founder_blocked: f64,
    pub clan_actions_claimed: f64,
    pub clan_actions_succeeded: f64,
    pub clan_actions_failed: f64,
    pub clan_actions_queue_age_avg_ms: f64,
    pub clan_actions_resolved: f64,
    pub clan_actions_released_unstarted: f64,
    pub clan_actions_deferred: f64,
    pub clan_actions_queue_pending: f64,
    pub clan_actions_queue_ready: f64,
    pub clan_actions_queue_running: f64,
    pub clan_actions_queue_oldest_ready_age_ms: f64,
    pub clan_actions_lease_recoveries: f64,
    pub clan_actions_release_conflicts: f64,
    pub clan_actions_budget_overruns: f64,
    pub clan_action_stages: Vec<KvNum>,
    pub clan_action_type_stages: Vec<KvNum>,
    pub clan_action_defer_p95_ms: f64,
    pub clan_founder_stages: Vec<KvNum>,
    pub clan_founder_budget_stops: f64,
    pub clan_founder_budget_overruns: f64,
    pub clan_level_ups: f64,
    pub clan_deposits_applied: f64,
    pub clan_active_goals: f64,
    pub clan_goal_replans: f64,
    pub clan_llm_requested: f64,
    pub clan_llm_selected: f64,
    pub clan_llm_fallback: f64,
    pub clan_llm_pending_entries: f64,
    pub clan_llm_prompt_tokens: f64,
    pub clan_llm_completion_tokens: f64,
    pub clan_context_builds: f64,
    pub clan_context_token_avg: f64,
    pub clan_candidates_cache_hits: f64,
    pub clan_titles_applied_clans: f64,
    pub clan_titles_applied_titles: f64,
    pub clan_title_llm_requested: f64,
    pub clan_title_llm_pending_entries: f64,
    pub clan_title_llm_prompt_tokens: f64,
    pub clan_title_llm_completion_tokens: f64,
    pub clan_market_purchases: f64,
    pub clan_market_deposited: f64,
    pub clan_party_started: f64,
    pub clan_party_succeeded: f64,
    pub clan_party_failed: f64,
    // Governor & clan worker & delay & bg jobs
    pub governor_mode: String,
    pub governor_used_ms: f64,
    pub governor_cap_ms: f64,
    pub governor_resources_count: f64,
    pub governor_admitted: f64,
    pub governor_deferred: f64,
    pub governor_completed: f64,
    pub governor_overruns: f64,
    pub governor_deferrals: Vec<KvNum>,
    pub governor_jobs: Vec<GovernorJobEntry>,
    pub clan_worker_running: bool,
    pub clan_worker_pending: f64,
    pub clan_worker_completed: f64,
    pub clan_worker_failures: f64,
    pub clan_worker_max_run_ms: f64,
    pub loop_delay_p95_ms: f64,
    pub loop_delay_p99_ms: f64,
    pub loop_delay_max_ms: f64,
    pub loop_delay_window_ms: f64,
    pub bg_jobs_registered: f64,
    pub bg_jobs_in_flight: f64,
    pub bg_jobs_tick_ms: f64,
    pub bg_jobs_due: f64,
    pub bg_jobs_started: f64,
    pub bg_jobs_completed: f64,
    pub bg_jobs_skipped: f64,
    pub bg_jobs_deferred: f64,
    pub bg_jobs_coalesced: f64,
    pub bg_jobs_errors: f64,
    // Heaps & commitQueue & coldWorker
    pub heaps_text: String,
    pub commit_stages: Vec<KvNum>,
    pub after_commit_steps: Vec<KvNum>,
    pub commit_triggers: Vec<KvNum>,
    pub commit_window_flushes: f64,
    pub commit_window_denied: f64,
    pub cold_worker_ready: bool,
    pub cold_worker_started: bool,
    pub cold_worker_heartbeat_age_ms: f64,
    pub worker_paused: bool,
    pub worker_stopping: bool,
    pub worker_heap_code: f64,
    pub worker_max_in_flight: f64,
    pub worker_selected: f64,
    pub worker_resolved: f64,
    pub worker_proposals: f64,
    pub worker_queue_head: QueueHeadInput,
    pub worker_in_flight: f64,
    pub worker_dirty: f64,
    pub worker_commanding: f64,
    pub worker_commanding_age_ms: f64,
    pub worker_in_flight_age_ms: f64,
    pub worker_party_capacity_bursts: f64,
    pub worker_party_capacity_deferrals: f64,
    pub worker_flushes: f64,
    pub worker_flush_rows: f64,
    pub worker_last_flush_rows: f64,
    pub worker_max_flush_rows: f64,
    pub worker_flush_reasons: Vec<KvNum>,
    pub worker_stall_recoveries: f64,
    pub worker_orphan_recoveries: f64,
    pub worker_near_held: f64,
    pub cold_worker_held_acks: f64,
    pub worker_late_acks: f64,
    pub cold_worker_ack_with: f64,
    pub cold_worker_ack_without: f64,
    pub worker_ack_unbuilt: f64,
    pub worker_proposal_compactions: f64,
    pub worker_proposal_oversize: f64,
    pub worker_proposal_oversize_rejected: f64,
    pub worker_event_loop_lag_p95_ms: f64,
    pub worker_event_loop_lag_max_ms: f64,
    pub worker_busy: WorkerBusyInput,
    pub commit_refused: Vec<KvNum>,
    pub stale_command: f64,
    pub reviews_sent: f64,
    pub reviews_ok: f64,
    pub review_refused: Vec<KvNum>,
    pub reviews_skipped: f64,
    pub reviews_plan: f64,
    pub reviews_buff: f64,
    pub reviews_training: f64,
    pub worker_heap_used_bytes: f64,
    pub worker_heap_after_gc: f64,
    pub worker_heap_after_gc_max10: f64,
    pub worker_restarts: f64,
    pub economy_hits: f64,
    pub economy_misses: f64,
    pub economy_held: f64,
    pub ipc_in: f64,
    pub ipc_out: f64,
    pub ipc_invalid: f64,
    pub ipc_duplicate: f64,
    pub ipc_rejects: Vec<KvNum>,
    pub commit_queue_depth: f64,
    pub commit_queue_p0: f64,
    pub commit_queue_p1: f64,
    pub commit_queue_p2: f64,
    pub commit_flow_committed: f64,
    pub commit_flow_stale: f64,
    pub commit_flow_rejected: f64,
    pub commit_lag_p95_ms: f64,
    pub commit_lag_oldest_ms: f64,
    pub commit_p95_ms: f64,
    pub commit_busy: f64,
    pub commit_retries: f64,
    pub worker_caches: WorkerCachesInput,
    pub main_kits: f64,
    pub snapshots_dirty: f64,
    pub snapshots_critical: f64,
    pub snapshots_in_flight: bool,
    pub last_snapshot_mode: String,
    pub last_snapshot_rows: f64,
    pub last_snapshot_pages: f64,
    pub last_snapshot_duration_ms: f64,
    pub snapshots_full_runs: f64,
    pub snapshots_dirty_runs: f64,
    pub snapshots_critical_runs: f64,
    pub snapshots_deferrals: f64,
    pub snapshots_yields: f64,
    pub near: NearTextInput,
    pub decision: DecisionTextInput,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SummaryBuildOutput {
    pub line: String,
    pub money_packet_missing: f64,
    pub money_packet_missing_total: f64,
    pub safety_repairs: String,
}

pub fn build_summary(input: &SummaryBuildInput) -> SummaryBuildOutput {
    let heap_mb = if is_truthy_js_num(input.heap_used_bytes) {
        js_round(input.heap_used_bytes / 1_048_576.0)
    } else {
        0.0
    };
    let lag = js_round(input.lag_ms);
    let max_lag = js_round(input.max_lag_ms);

    let money_packet_missing =
        (input.money_packet_missing_total - input.last_money_packet_missing).max(0.0);
    let safety_repairs = if input.safety_repairs.is_empty() {
        "0/0/0".to_string()
    } else {
        input
            .safety_repairs
            .iter()
            .map(|&v| fmt_js_num(v))
            .collect::<Vec<_>>()
            .join("/")
    };

    // Farm capacity rollup
    let mut fc_spots: u64 = 0;
    let mut fc_violations: u64 = 0;
    let mut fc_max_reserved: f64 = 0.0;
    let mut fc_max_excess: f64 = 0.0;
    let mut fc_worst_spot = "none".to_string();
    let mut fc_worst_reserved: f64 = 0.0;
    let mut fc_worst_capacity: f64 = 0.0;
    let mut fc_worst_excess: f64 = 0.0;
    for sample in &input.farm_spots {
        if !is_truthy_js_num(sample.present) {
            continue;
        }
        fc_spots += 1;
        if sample.present > fc_max_reserved {
            fc_max_reserved = sample.present;
        }
        if sample.present > sample.capacity {
            fc_violations += 1;
            let excess = sample.present - sample.capacity;
            if excess > fc_max_excess {
                fc_max_excess = excess;
            }
            if excess > fc_worst_excess {
                fc_worst_spot = sample.spot_id.clone();
                fc_worst_reserved = sample.present;
                fc_worst_capacity = sample.capacity;
                fc_worst_excess = excess;
            }
        }
    }

    // DB top-3 overBudget & failure/refusal ops
    let mut over_budget = input.db_over_budget.clone();
    over_budget.sort_by(|a, b| {
        f64_cmp_desc(a.count, b.count).then_with(|| locale_cmp_ascii(&a.operation, &b.operation))
    });
    let database_over_budget = if over_budget.is_empty() {
        "none".to_string()
    } else {
        over_budget
            .into_iter()
            .take(3)
            .map(|e| format!("{}:{}:{}ms", e.operation, fmt_js_num(e.count), fmt_js_num(e.max_ms)))
            .collect::<Vec<_>>()
            .join("|")
    };

    let format_db_ops = |is_failure: bool| -> String {
        let mut items: Vec<(&str, f64)> = input
            .db_ops
            .iter()
            .filter_map(|op| {
                let v = num_or_zero(if is_failure { op.failures } else { op.refusals });
                if v > 0.0 {
                    Some((op.operation.as_str(), v))
                } else {
                    None
                }
            })
            .collect();
        if items.is_empty() {
            return "none".to_string();
        }
        items.sort_by(|a, b| f64_cmp_desc(a.1, b.1).then_with(|| locale_cmp_ascii(a.0, b.0)));
        items
            .into_iter()
            .map(|(op, v)| format!("{op}:{}", fmt_js_num(v)))
            .collect::<Vec<_>>()
            .join("|")
    };
    let database_failure_ops = format_db_ops(true);
    let database_refusal_ops = format_db_ops(false);

    let checkpoint_debt =
        (num_or_zero(input.checkpoint_log_frames) - num_or_zero(input.checkpoint_checkpointed_frames)).max(0.0);
    let checkpoint_state = if input.checkpoint_ready {
        "ready"
    } else if input.checkpoint_started {
        "starting"
    } else {
        "stopped"
    };
    let checkpoint_busy_str = if input.checkpoint_in_flight {
        "busy"
    } else {
        "idle"
    };

    let governor_jobs = if input.governor_jobs.is_empty() {
        "none".to_string()
    } else {
        input
            .governor_jobs
            .iter()
            .map(|j| {
                let granted_avg = js_round(num_or_zero(j.granted_ms) / num_or_zero(j.admitted).max(1.0));
                let actual_avg = js_round(num_or_zero(j.actual_ms) / num_or_zero(j.completed).max(1.0));
                format!(
                    "{}:{}/{}/{}/{}:{}>{}ms",
                    j.job,
                    fmt_js_num(num_or_zero(j.admitted)),
                    fmt_js_num(num_or_zero(j.deferred)),
                    fmt_js_num(num_or_zero(j.completed)),
                    fmt_js_num(num_or_zero(j.overruns)),
                    fmt_js_num(granted_avg),
                    fmt_js_num(actual_avg),
                )
            })
            .collect::<Vec<_>>()
            .join("|")
    };

    let lod_subsystems = if input.lod_subsystems.is_empty() {
        "none".to_string()
    } else {
        input
            .lod_subsystems
            .iter()
            .map(|s| {
                format!(
                    "{}:{}/{}/{}",
                    s.name,
                    fmt_js_num(num_or_zero(s.count)),
                    fmt_js_num(num_or_zero(s.p95_ms)),
                    fmt_js_num(num_or_zero(s.items)),
                )
            })
            .collect::<Vec<_>>()
            .join("|")
    };

    let worker_queue_head = if !input.worker_queue_head.present {
        "unknown".to_string()
    } else if input.worker_queue_head.kind == "empty" {
        "empty".to_string()
    } else {
        format!(
            "{}/{}/{}/{}s",
            input.worker_queue_head.kind,
            if input.worker_queue_head.current {
                "current"
            } else {
                "stale"
            },
            if input.worker_queue_head.overdue {
                "overdue"
            } else {
                "future"
            },
            fmt_round(input.worker_queue_head.age_ms / 1000.0)
        )
    };

    let review_refused = if input.review_refused.is_empty() {
        "refused:0".to_string()
    } else {
        input
            .review_refused
            .iter()
            .map(|r| format!("refused:{}:{}", r.key, fmt_js_num(r.val)))
            .collect::<Vec<_>>()
            .join("|")
    };
    let reviews = format!(
        "sent:{}|ok:{}|{}|skipped:{}|plan:{}|buff:{}|training:{}",
        fmt_js_num(num_or_zero(input.reviews_sent)),
        fmt_js_num(num_or_zero(input.reviews_ok)),
        review_refused,
        fmt_js_num(num_or_zero(input.reviews_skipped)),
        fmt_js_num(num_or_zero(input.reviews_plan)),
        fmt_js_num(num_or_zero(input.reviews_buff)),
        fmt_js_num(num_or_zero(input.reviews_training)),
    );

    let mut line = String::with_capacity(4096);
    let _ = write!(
        line,
        "hot={} warm={} cold={} parties={} persisted={} merchants={} coldDue={} coldDueAll={} coldDueHigh={} coldReplans={} coldDueAge={}s partyRequests={} partyRequired={} partyPreferred={} partyBlocked={} partyMaxAge={}s partyRequiredReasons={} marketListings={} marketSpeculative={} marketBuyStores={} marketBuys={} marketItems={} marketAdena={} dynamicBuyerSales={} dynamicBuyerItems={} dynamicBuyerAdena={} staticBuyerSales={} staticBuyerItems={} staticBuyerAdena={} marketNoOffer={} marketFundingShort={} marketSoldOut={} marketExpired={} marketDemandClosed={} marketDemandPruned={} ticks={} resolves={} partyResolves={} combatActions={} skillUses={} heals={} skipped={} skipReasons={} activations={} activationRefusals={} lateInViewActivations={} lateInViewWalkers={} refusalReasons={} cooldowns={} partyForms={} partyRecruits={} partyDissolves={} partyFormP95={}ms partyAssembly={}/{} partyMeetingCut={} partyFormBudgetStops={} partyFormDeferrals={} partyFormStages={} dbFlushes={} resolveAvg={}ms resolveP95={}ms schedulerMode={} playerMode={} realPlayers={} connectingPlayers={} companions={} schedulerLag={}ms backgroundDeferrals={} slowResolves={} actorPath={}/{}/{}ms companionPath={}/{}/{}ms pathWorkers={}w/{}b/{}q/{}mq/{}ok/{}err/{}rej/{}stale {} {} {} raidAggro={}/{} raidMinions={}/{}/{} raidIndex={}b/{}m/{}r/{}s npcDecay={}s/{}e/{}r/{}d {} heap={}MB lag={}ms lagSustained={}ms maxLag={}ms",
        fmt_js_num(input.hot),
        fmt_js_num(input.warm),
        fmt_js_num(input.cold),
        fmt_js_num(input.parties),
        fmt_js_num(input.persisted),
        fmt_js_num(input.merchants),
        fmt_js_num(input.cold_due_overdue),
        fmt_js_num(input.cold_due_all),
        fmt_js_num(input.cold_due_high_level),
        fmt_js_num(input.cold_due_replans),
        fmt_round(input.cold_due_oldest_age_ms / 1000.0),
        fmt_js_num(input.party_req_total),
        fmt_js_num(input.party_req_required),
        fmt_js_num(input.party_req_preferred),
        fmt_js_num(input.party_req_blocked),
        fmt_round(input.party_req_max_age_ms / 1000.0),
        format_kv_pipe(&input.party_required_reasons, "none"),
        fmt_js_num(input.listings_opened),
        fmt_js_num(input.speculative_listings),
        fmt_js_num(input.buy_stores_opened),
        fmt_js_num(input.purchases),
        fmt_js_num(input.items_sold),
        fmt_js_num(input.adena_traded),
        fmt_js_num(input.dynamic_buyer_sales),
        fmt_js_num(input.dynamic_buyer_items),
        fmt_js_num(input.dynamic_buyer_adena),
        fmt_js_num(input.static_buyer_sales),
        fmt_js_num(input.static_buyer_items),
        fmt_js_num(input.static_buyer_adena),
        fmt_js_num(input.market_no_offer),
        fmt_js_num(input.market_funding_short),
        fmt_js_num(input.market_sold_out),
        fmt_js_num(input.market_expired),
        fmt_js_num(input.market_demand_closed),
        fmt_js_num(input.market_demand_pruned_items),
        fmt_js_num(input.hot_ticks),
        fmt_js_num(input.background_resolves),
        fmt_js_num(input.party_resolves),
        fmt_js_num(input.combat_actions),
        fmt_js_num(input.skill_uses),
        fmt_js_num(input.heals),
        fmt_js_num(input.skipped_resolves),
        format_kv_pipe(&input.skip_reasons, "none"),
        fmt_js_num(input.activations),
        fmt_js_num(num_or_zero(input.activation_refusals)),
        fmt_js_num(num_or_zero(input.late_in_view_activations)),
        fmt_js_num(num_or_zero(input.late_in_view_walkers)),
        format_kv_pipe(&input.refusal_reasons, "none"),
        fmt_js_num(input.cooldowns),
        fmt_js_num(input.party_formations),
        fmt_js_num(input.party_recruits),
        fmt_js_num(input.party_dissolutions),
        fmt_js_num(num_or_zero(input.party_form_p95_ms)),
        fmt_js_num(num_or_zero(input.assembly_events)),
        fmt_js_num(num_or_zero(input.assembly_attempts)),
        fmt_js_num(num_or_zero(input.assembly_meeting_cut)),
        fmt_js_num(num_or_zero(input.party_form_budget_stops)),
        fmt_js_num(num_or_zero(input.party_form_deferrals)),
        format_kv_pipe(&input.party_form_stages, "none"),
        fmt_js_num(input.db_flushes),
        fmt_js_num(num_or_zero(input.resolve_avg_ms)),
        fmt_js_num(num_or_zero(input.resolve_p95_ms)),
        if input.scheduler_mode.is_empty() { "unknown" } else { input.scheduler_mode.as_str() },
        if input.player_mode.is_empty() { "idle" } else { input.player_mode.as_str() },
        fmt_js_num(num_or_zero(input.real_players)),
        fmt_js_num(num_or_zero(input.connecting_players)),
        fmt_js_num(num_or_zero(input.companions)),
        fmt_js_num(num_or_zero(input.scheduler_lag_ms)),
        fmt_js_num(num_or_zero(input.background_deferrals)),
        fmt_js_num(num_or_zero(input.slow_resolves)),
        fmt_js_num(num_or_zero(input.actor_path_count)),
        fmt_js_num(num_or_zero(input.actor_path_p95_ms)),
        fmt_js_num(num_or_zero(input.actor_path_max_ms)),
        fmt_js_num(num_or_zero(input.companion_path_count)),
        fmt_js_num(num_or_zero(input.companion_path_p95_ms)),
        fmt_js_num(num_or_zero(input.companion_path_max_ms)),
        fmt_js_num(num_or_zero(input.path_workers.workers)),
        fmt_js_num(num_or_zero(input.path_busy)),
        fmt_js_num(num_or_zero(input.path_queue)),
        fmt_js_num(num_or_zero(input.path_max_queue)),
        fmt_js_num(num_or_zero(input.path_completed)),
        fmt_js_num(num_or_zero(input.path_errors)),
        fmt_js_num(num_or_zero(input.path_rejected)),
        fmt_js_num(num_or_zero(input.path_stale)),
        format_path_pool_text(&input.path_workers),
        format_packet_refused_text(&input.packet_refused),
        format_swallowed_text(&input.swallowed_counts),
        fmt_js_num(num_or_zero(input.raid_engagements)),
        fmt_js_num(num_or_zero(input.raid_minions_alerted)),
        fmt_js_num(num_or_zero(input.raid_refills)),
        fmt_js_num(num_or_zero(input.raid_group_visits)),
        fmt_js_num(num_or_zero(input.raid_removal_feeds)),
        fmt_js_num(num_or_zero(input.raid_bosses)),
        fmt_js_num(num_or_zero(input.raid_minions)),
        fmt_js_num(num_or_zero(input.raid_rebuilds)),
        fmt_js_num(num_or_zero(input.raid_objects_scanned)),
        fmt_js_num(num_or_zero(input.npc_decay_scheduled)),
        fmt_js_num(num_or_zero(input.npc_decay_expired)),
        fmt_js_num(num_or_zero(input.npc_decay_retries)),
        fmt_js_num(num_or_zero(input.npc_decay_discarded)),
        format_npc_hate_text(&input.npc_hate),
        fmt_js_num(heap_mb),
        fmt_js_num(lag),
        fmt_js_num(input.sustained_lag_ms),
        fmt_js_num(max_lag),
    );

    let _ = write!(
        line,
        " moneyPacketMissing={} coldBuffSales={}/{}/{} improvementDeferred={} improvementRetired={} planDeferred={} floorCandidates={} floorAccepted={} floorRejected={} floorGeo={}/{}/{} floorP95={}ms floorReasons={} companionWorkers={}b/{}q lod={}/{}/{} lodTicks={}/{}/{} lodDeferred={} lodPromotions={} aiP95={}ms statusP95={}ms botPackets={}/{}/{} lodStages={} clanFinanceMs={} safetyRepairs={} boardReviewWakeups={}",
        fmt_js_num(money_packet_missing),
        fmt_js_num(input.cold_buff_offers),
        fmt_js_num(input.cold_buff_sold),
        fmt_js_num(input.cold_buff_dropped),
        fmt_js_num(input.improvement_deferred),
        fmt_js_num(input.improvement_retired),
        fmt_js_num(num_or_zero(input.plan_deferred)),
        fmt_js_num(num_or_zero(input.floor_candidates)),
        fmt_js_num(num_or_zero(input.floor_accepted)),
        fmt_js_num(num_or_zero(input.floor_rejected)),
        fmt_js_num(num_or_zero(input.floor_geo_checks)),
        fmt_js_num(num_or_zero(input.floor_cache_hits)),
        fmt_js_num(num_or_zero(input.floor_budget_deferred)),
        fmt_js_num(num_or_zero(input.floor_p95_ms)),
        format_kv_pipe(&input.floor_reasons, "none"),
        fmt_js_num(num_or_zero(input.path_companion_busy)),
        fmt_js_num(num_or_zero(input.path_companion_queue)),
        fmt_js_num(input.lod_full),
        fmt_js_num(input.lod_visible),
        fmt_js_num(input.lod_preload),
        fmt_js_num(num_or_zero(input.lod_full_ticks)),
        fmt_js_num(num_or_zero(input.lod_visible_ticks)),
        fmt_js_num(num_or_zero(input.lod_preload_ticks)),
        fmt_js_num(num_or_zero(input.lod_deferrals)),
        fmt_js_num(num_or_zero(input.lod_promotions)),
        fmt_js_num(num_or_zero(input.lod_tick_p95_ms)),
        fmt_js_num(num_or_zero(input.lod_status_p95_ms)),
        fmt_js_num(num_or_zero(input.lod_packet_broadcasts)),
        fmt_js_num(num_or_zero(input.lod_packet_skips)),
        fmt_js_num(num_or_zero(input.lod_packet_recipients)),
        lod_subsystems,
        fmt_js_num(input.clan_finance_ms),
        safety_repairs,
        fmt_js_num(num_or_zero(input.board_review_wakeups)),
    );

    let _ = write!(
        line,
        " hotDispatch={}/{}/{} hotDispatchFlow={}/{}/{}/{}/{} hotDispatchWait={}/{}ms hotDispatchRun={}/{}ms",
        fmt_js_num(num_or_zero(input.hot_dispatch_depth)),
        fmt_js_num(num_or_zero(input.hot_dispatch_urgent_depth)),
        fmt_js_num(num_or_zero(input.hot_dispatch_max_depth)),
        fmt_js_num(num_or_zero(input.hot_dispatch_enqueued)),
        fmt_js_num(num_or_zero(input.hot_dispatch_completed)),
        fmt_js_num(num_or_zero(input.hot_dispatch_coalesced)),
        fmt_js_num(num_or_zero(input.hot_dispatch_canceled)),
        fmt_js_num(num_or_zero(input.hot_dispatch_errors)),
        fmt_js_num(num_or_zero(input.hot_dispatch_wait_p95_ms)),
        fmt_js_num(num_or_zero(input.hot_dispatch_wait_max_ms)),
        fmt_js_num(num_or_zero(input.hot_dispatch_run_p95_ms)),
        fmt_js_num(num_or_zero(input.hot_dispatch_run_max_ms)),
    );

    let _ = write!(
        line,
        " coldOwner={} coldOwnerRejected={} coldOwnerErrors={} coldOwnerLegacy={} legacyConflicts={} coldOwnerLegacyReasons={} coldOwnerRejectReasons={} coldOwnerCommitP95={}ms coldOwnerHandoffs={} farmCapacity={}/{}/{}/{} farmWorst={}:{}/{} dbQueue={}/{} dbSnapshots={} dbFailures={} dbFailureOps={} dbRefusals={} dbRefusalOps={} dbOverBudget={} dbBusy={} checkpoint={}/{} checkpointRuns={}/{}/{}/{} checkpointP95={}ms checkpointFrames={} checkpointDebt={} checkpointWal={}MB checkpointResets={}/{}/{} checkpointRestarts={}",
        fmt_js_num(num_or_zero(input.cold_owner_committed)),
        fmt_js_num(num_or_zero(input.cold_owner_rejected)),
        fmt_js_num(num_or_zero(input.cold_owner_errors)),
        fmt_js_num(num_or_zero(input.cold_owner_legacy_deferred)),
        fmt_js_num(num_or_zero(input.legacy_ownership_conflicts)),
        format_kv_pipe(&input.cold_owner_legacy_reasons, "none"),
        format_kv_pipe(&input.cold_owner_reject_reasons, "none"),
        fmt_js_num(num_or_zero(input.cold_owner_commit_p95_ms)),
        fmt_js_num(num_or_zero(input.cold_owner_handoffs)),
        fc_spots,
        fc_violations,
        fmt_js_num(fc_max_reserved),
        fmt_js_num(fc_max_excess),
        fc_worst_spot,
        fmt_js_num(fc_worst_reserved),
        fmt_js_num(fc_worst_capacity),
        fmt_js_num(num_or_zero(input.db_pending)),
        fmt_js_num(num_or_zero(input.db_max_pending)),
        fmt_js_num(num_or_zero(input.db_snapshots)),
        fmt_js_num(num_or_zero(input.db_failures)),
        database_failure_ops,
        fmt_js_num(num_or_zero(input.db_refusals)),
        database_refusal_ops,
        database_over_budget,
        fmt_js_num(num_or_zero(input.cold_owner_db_busy)),
        checkpoint_state,
        checkpoint_busy_str,
        fmt_js_num(num_or_zero(input.checkpoint_completed)),
        fmt_js_num(num_or_zero(input.checkpoint_skipped)),
        fmt_js_num(num_or_zero(input.checkpoint_busy)),
        fmt_js_num(num_or_zero(input.checkpoint_errors)),
        fmt_js_num(num_or_zero(input.checkpoint_p95_ms)),
        fmt_js_num(num_or_zero(input.checkpoint_frames)),
        fmt_js_num(checkpoint_debt),
        fmt_round(num_or_zero(input.checkpoint_after_bytes) / 1_048_576.0),
        fmt_js_num(num_or_zero(input.checkpoint_resets)),
        fmt_js_num(num_or_zero(input.checkpoint_reset_busy)),
        fmt_js_num(num_or_zero(input.checkpoint_reset_errors)),
        fmt_js_num(num_or_zero(input.checkpoint_restarts)),
    );

    let _ = write!(
        line,
        " stateRetention={}/{}/{} stateRetentionNext={} stateRetentionP95={}ms stateRetentionRows={} maintenanceRefusals={} stateRetentionErrors={} stateRetentionOverruns={}",
        fmt_js_num(num_or_zero(input.state_retention_runs)),
        fmt_js_num(num_or_zero(input.state_retention_rows)),
        if input.state_retention_policy.is_empty() { "none" } else { input.state_retention_policy.as_str() },
        if input.state_retention_next_policy.is_empty() { "none" } else { input.state_retention_next_policy.as_str() },
        fmt_js_num(num_or_zero(input.state_retention_p95_ms)),
        format_kv_pipe(&input.state_retention_policy_rows, "none"),
        format_kv_pipe(&input.maintenance_refusals, "none"),
        fmt_js_num(num_or_zero(input.state_retention_errors)),
        fmt_js_num(num_or_zero(input.state_retention_overruns)),
    );

    let _ = write!(
        line,
        " clanSim={}/{}/{} clanActions={}/{}/{}/{}ms clanActionFlow={}/{}/{}/{} clanActionQueue={}/{}/{}/{}s clanActionLease={}/{}/{} clanActionP95={} clanActionTypeP95={} clanActionDeferP95={}ms clanFounderP95={} clanFounderBudget={}/{} clanLevels={} clanDeposits={} clanGoals={}/{} clanLlm={}/{}/{}/{} clanLlmTokens={}/{} clanContext={}/{}/{} clanTitles={}/{}/{}/{} clanTitleTokens={}/{} clanMarket={}/{} clanParty={}/{}/{}",
        fmt_js_num(num_or_zero(input.clan_founder_created)),
        fmt_js_num(num_or_zero(input.clan_existing_joins)),
        fmt_js_num(num_or_zero(input.clan_founder_blocked)),
        fmt_js_num(num_or_zero(input.clan_actions_claimed)),
        fmt_js_num(num_or_zero(input.clan_actions_succeeded)),
        fmt_js_num(num_or_zero(input.clan_actions_failed)),
        fmt_js_num(num_or_zero(input.clan_actions_queue_age_avg_ms)),
        fmt_js_num(num_or_zero(input.clan_actions_claimed)),
        fmt_js_num(num_or_zero(input.clan_actions_resolved)),
        fmt_js_num(num_or_zero(input.clan_actions_released_unstarted)),
        fmt_js_num(num_or_zero(input.clan_actions_deferred)),
        fmt_js_num(num_or_zero(input.clan_actions_queue_pending)),
        fmt_js_num(num_or_zero(input.clan_actions_queue_ready)),
        fmt_js_num(num_or_zero(input.clan_actions_queue_running)),
        fmt_round(num_or_zero(input.clan_actions_queue_oldest_ready_age_ms) / 1000.0),
        fmt_js_num(num_or_zero(input.clan_actions_lease_recoveries)),
        fmt_js_num(num_or_zero(input.clan_actions_release_conflicts)),
        fmt_js_num(num_or_zero(input.clan_actions_budget_overruns)),
        format_kv_pipe(&input.clan_action_stages, "none"),
        format_kv_pipe(&input.clan_action_type_stages, "none"),
        fmt_js_num(num_or_zero(input.clan_action_defer_p95_ms)),
        format_kv_pipe(&input.clan_founder_stages, "none"),
        fmt_js_num(num_or_zero(input.clan_founder_budget_stops)),
        fmt_js_num(num_or_zero(input.clan_founder_budget_overruns)),
        fmt_js_num(num_or_zero(input.clan_level_ups)),
        fmt_js_num(num_or_zero(input.clan_deposits_applied)),
        fmt_js_num(num_or_zero(input.clan_active_goals)),
        fmt_js_num(num_or_zero(input.clan_goal_replans)),
        fmt_js_num(num_or_zero(input.clan_llm_requested)),
        fmt_js_num(num_or_zero(input.clan_llm_selected)),
        fmt_js_num(num_or_zero(input.clan_llm_fallback)),
        fmt_js_num(num_or_zero(input.clan_llm_pending_entries)),
        fmt_js_num(num_or_zero(input.clan_llm_prompt_tokens)),
        fmt_js_num(num_or_zero(input.clan_llm_completion_tokens)),
        fmt_js_num(num_or_zero(input.clan_context_builds)),
        fmt_round(num_or_zero(input.clan_context_token_avg)),
        fmt_js_num(num_or_zero(input.clan_candidates_cache_hits)),
        fmt_js_num(num_or_zero(input.clan_titles_applied_clans)),
        fmt_js_num(num_or_zero(input.clan_titles_applied_titles)),
        fmt_js_num(num_or_zero(input.clan_title_llm_requested)),
        fmt_js_num(num_or_zero(input.clan_title_llm_pending_entries)),
        fmt_js_num(num_or_zero(input.clan_title_llm_prompt_tokens)),
        fmt_js_num(num_or_zero(input.clan_title_llm_completion_tokens)),
        fmt_js_num(num_or_zero(input.clan_market_purchases)),
        fmt_js_num(num_or_zero(input.clan_market_deposited)),
        fmt_js_num(num_or_zero(input.clan_party_started)),
        fmt_js_num(num_or_zero(input.clan_party_succeeded)),
        fmt_js_num(num_or_zero(input.clan_party_failed)),
    );

    let _ = write!(
        line,
        " bgGovernor={}/{}/{}/{} bgGovernorFlow={}/{}/{}/{} bgGovernorDeferrals={} clanPlannerWorker={}/{}/{}/{} clanPlannerRunMax={}ms loopDelay={}/{}/{}ms:{}ms bgGovernorJobs={} bgJobs={}/{}/{}ms bgJobFlow={}/{}/{}/{}/{}/{}/{}",
        if input.governor_mode.is_empty() { "idle" } else { input.governor_mode.as_str() },
        fmt_js_num(num_or_zero(input.governor_used_ms)),
        fmt_js_num(num_or_zero(input.governor_cap_ms)),
        fmt_js_num(num_or_zero(input.governor_resources_count)),
        fmt_js_num(num_or_zero(input.governor_admitted)),
        fmt_js_num(num_or_zero(input.governor_deferred)),
        fmt_js_num(num_or_zero(input.governor_completed)),
        fmt_js_num(num_or_zero(input.governor_overruns)),
        format_kv_pipe(&input.governor_deferrals, "none"),
        if input.clan_worker_running { "ready" } else { "idle" },
        fmt_js_num(num_or_zero(input.clan_worker_pending)),
        fmt_js_num(num_or_zero(input.clan_worker_completed)),
        fmt_js_num(num_or_zero(input.clan_worker_failures)),
        fmt_round(num_or_zero(input.clan_worker_max_run_ms)),
        fmt_js_num(num_or_zero(input.loop_delay_p95_ms)),
        fmt_js_num(num_or_zero(input.loop_delay_p99_ms)),
        fmt_js_num(num_or_zero(input.loop_delay_max_ms)),
        fmt_js_num(num_or_zero(input.loop_delay_window_ms)),
        governor_jobs,
        fmt_js_num(num_or_zero(input.bg_jobs_registered)),
        fmt_js_num(num_or_zero(input.bg_jobs_in_flight)),
        fmt_js_num(num_or_zero(input.bg_jobs_tick_ms)),
        fmt_js_num(num_or_zero(input.bg_jobs_due)),
        fmt_js_num(num_or_zero(input.bg_jobs_started)),
        fmt_js_num(num_or_zero(input.bg_jobs_completed)),
        fmt_js_num(num_or_zero(input.bg_jobs_skipped)),
        fmt_js_num(num_or_zero(input.bg_jobs_deferred)),
        fmt_js_num(num_or_zero(input.bg_jobs_coalesced)),
        fmt_js_num(num_or_zero(input.bg_jobs_errors)),
    );

    let _ = write!(
        line,
        " heaps={} commitStages={} afterCommitSteps={} commitTriggers={} commitWindow={}/{} coldWorker={}/{}ms workerState={}/{}/{}h workerLimit={} workerFlow={}/{}/{} workerQueueHead={} workerFlight={}/{}/{}:{}s/{}s workerPartyCapacity={}/{} workerFlush={}/{}/{}/{}:{} workerRecovery={}/{} workerNearHeld={} heldAcks={}/{} ackState={}/{}/{} workerPayload={}/{}/{} workerLoop={}/{}ms {} commitRefused={} staleCommand={} reviews={} workerHeap={}MB workerHeapGc={}/{}MB workerRestarts={} economyDecisions={}/{}/{} ipc={}/{}/{}/{} ipcRejects={} commitQueue={}/{}/{}/{} commitFlow={}/{}/{} commitLag={}/{}ms commitP95={}ms commitBusy={}/{}",
        input.heaps_text,
        format_kv_pipe(&input.commit_stages, "none"),
        format_kv_pipe(&input.after_commit_steps, "none"),
        format_kv_pipe(&input.commit_triggers, "none"),
        fmt_js_num(num_or_zero(input.commit_window_flushes)),
        fmt_js_num(num_or_zero(input.commit_window_denied)),
        if input.cold_worker_ready { "ready" } else if input.cold_worker_started { "starting" } else { "stopped" },
        fmt_js_num(finite_or(input.cold_worker_heartbeat_age_ms, -1.0)),
        if input.worker_paused { "paused" } else { "running" },
        if input.worker_stopping { "stopping" } else { "active" },
        fmt_js_num(num_or_zero(input.worker_heap_code)),
        fmt_js_num(num_or_zero(input.worker_max_in_flight)),
        fmt_js_num(num_or_zero(input.worker_selected)),
        fmt_js_num(num_or_zero(input.worker_resolved)),
        fmt_js_num(num_or_zero(input.worker_proposals)),
        worker_queue_head,
        fmt_js_num(num_or_zero(input.worker_in_flight)),
        fmt_js_num(num_or_zero(input.worker_dirty)),
        fmt_js_num(num_or_zero(input.worker_commanding)),
        fmt_round(num_or_zero(input.worker_commanding_age_ms) / 1000.0),
        fmt_round(num_or_zero(input.worker_in_flight_age_ms) / 1000.0),
        fmt_js_num(num_or_zero(input.worker_party_capacity_bursts)),
        fmt_js_num(num_or_zero(input.worker_party_capacity_deferrals)),
        fmt_js_num(num_or_zero(input.worker_flushes)),
        fmt_js_num(num_or_zero(input.worker_flush_rows)),
        fmt_js_num(num_or_zero(input.worker_last_flush_rows)),
        fmt_js_num(num_or_zero(input.worker_max_flush_rows)),
        format_kv_pipe(&input.worker_flush_reasons, "none"),
        fmt_js_num(num_or_zero(input.worker_stall_recoveries)),
        fmt_js_num(num_or_zero(input.worker_orphan_recoveries)),
        fmt_js_num(num_or_zero(input.worker_near_held)),
        fmt_js_num(num_or_zero(input.cold_worker_held_acks)),
        fmt_js_num(num_or_zero(input.worker_late_acks)),
        fmt_js_num(num_or_zero(input.cold_worker_ack_with)),
        fmt_js_num(num_or_zero(input.cold_worker_ack_without)),
        fmt_js_num(num_or_zero(input.worker_ack_unbuilt)),
        fmt_js_num(num_or_zero(input.worker_proposal_compactions)),
        fmt_js_num(num_or_zero(input.worker_proposal_oversize)),
        fmt_js_num(num_or_zero(input.worker_proposal_oversize_rejected)),
        fmt_round(num_or_zero(input.worker_event_loop_lag_p95_ms)),
        fmt_round(num_or_zero(input.worker_event_loop_lag_max_ms)),
        format_worker_busy_text(&input.worker_busy),
        format_kv_pipe(&input.commit_refused, "none"),
        fmt_js_num(num_or_zero(input.stale_command)),
        reviews,
        fmt_round(num_or_zero(input.worker_heap_used_bytes) / 1_048_576.0),
        mb_or_dash(input.worker_heap_after_gc),
        mb_or_dash(input.worker_heap_after_gc_max10),
        fmt_js_num(num_or_zero(input.worker_restarts)),
        fmt_js_num(num_or_zero(input.economy_hits)),
        fmt_js_num(num_or_zero(input.economy_misses)),
        fmt_js_num(num_or_zero(input.economy_held)),
        fmt_js_num(num_or_zero(input.ipc_in)),
        fmt_js_num(num_or_zero(input.ipc_out)),
        fmt_js_num(num_or_zero(input.ipc_invalid)),
        fmt_js_num(num_or_zero(input.ipc_duplicate)),
        format_kv_pipe(&input.ipc_rejects, "none"),
        fmt_js_num(num_or_zero(input.commit_queue_depth)),
        fmt_js_num(num_or_zero(input.commit_queue_p0)),
        fmt_js_num(num_or_zero(input.commit_queue_p1)),
        fmt_js_num(num_or_zero(input.commit_queue_p2)),
        fmt_js_num(num_or_zero(input.commit_flow_committed)),
        fmt_js_num(num_or_zero(input.commit_flow_stale)),
        fmt_js_num(num_or_zero(input.commit_flow_rejected)),
        fmt_js_num(num_or_zero(input.commit_lag_p95_ms)),
        fmt_js_num(num_or_zero(input.commit_lag_oldest_ms)),
        fmt_js_num(num_or_zero(input.commit_p95_ms)),
        fmt_js_num(num_or_zero(input.commit_busy)),
        fmt_js_num(num_or_zero(input.commit_retries)),
    );

    if input.worker_caches.present {
        let s = &input.worker_caches;
        let _ = write!(
            line,
            " workerCaches=s:{}/{}/{}/{}/{}:{}/{}:{}/{}/{}/{}:{}/{}:{}/{},k:{}",
            fmt_js_num(num_or_zero(s.memo)),
            fmt_js_num(num_or_zero(s.best)),
            fmt_js_num(num_or_zero(s.income)),
            fmt_js_num(num_or_zero(s.bases)),
            fmt_js_num(num_or_zero(s.cells)),
            fmt_js_num(num_or_zero(s.memo_hits)),
            fmt_js_num(num_or_zero(s.memo_misses)),
            fmt_js_num(num_or_zero(s.memo_evictions)),
            fmt_js_num(num_or_zero(s.income_evictions)),
            fmt_js_num(num_or_zero(s.base_evictions)),
            fmt_js_num(num_or_zero(s.resets)),
            fmt_js_num(num_or_zero(s.best_hits)),
            fmt_js_num(num_or_zero(s.best_misses)),
            fmt_js_num(num_or_zero(s.income_hits)),
            fmt_js_num(num_or_zero(s.income_misses)),
            fmt_js_num(num_or_zero(s.kit_profiles)),
        );
    }

    let _ = write!(
        line,
        " mainKits={} snapshot={}/{}/{} snapshotLast={}/{}/{}/{}ms snapshotRuns={}/{}/{} snapshotDeferrals={} snapshotYields={} {}{}",
        fmt_js_num(input.main_kits),
        fmt_js_num(num_or_zero(input.snapshots_dirty)),
        fmt_js_num(num_or_zero(input.snapshots_critical)),
        if input.snapshots_in_flight { 1 } else { 0 },
        if input.last_snapshot_mode.is_empty() { "none" } else { input.last_snapshot_mode.as_str() },
        fmt_js_num(num_or_zero(input.last_snapshot_rows)),
        fmt_js_num(num_or_zero(input.last_snapshot_pages)),
        fmt_js_num(num_or_zero(input.last_snapshot_duration_ms)),
        fmt_js_num(num_or_zero(input.snapshots_full_runs)),
        fmt_js_num(num_or_zero(input.snapshots_dirty_runs)),
        fmt_js_num(num_or_zero(input.snapshots_critical_runs)),
        fmt_js_num(num_or_zero(input.snapshots_deferrals)),
        fmt_js_num(num_or_zero(input.snapshots_yields)),
        format_near_text(&input.near),
        format_decision_text(&input.decision),
    );

    SummaryBuildOutput {
        line,
        money_packet_missing,
        money_packet_missing_total: input.money_packet_missing_total,
        safety_repairs,
    }
}

// ===========================================================================
// Comprehensive Unit Tests
// ===========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn membership_normalization_dedup_signed_zero_nan_and_leader() {
        // Positive control: deduplication and invalid leader fallback to first valid member
        let res = normalize_membership(999.0, &[101.0, 101.0, 102.0]);
        assert_eq!(res.leader_id, 101.0);
        assert_eq!(res.member_ids, vec![101.0, 102.0]);

        // Keeps valid requested leader
        let res2 = normalize_membership(102.0, &[101.0, 102.0]);
        assert_eq!(res2.leader_id, 102.0);

        // Edge cases: NaN, -0.0, 0.0 filtered out; -0.0 equals 0.0 for leader lookup
        let res3 = normalize_membership(-0.0, &[f64::NAN, 0.0, -0.0, 5.0, 5.0]);
        assert_eq!(res3.leader_id, 5.0);
        assert_eq!(res3.member_ids, vec![5.0]);

        // Empty roster yields leader 0
        let res4 = normalize_membership(10.0, &[0.0, f64::NAN]);
        assert_eq!(res4.leader_id, 0.0);
        assert!(res4.member_ids.is_empty());
    }

    #[test]
    fn prepare_party_commit_positive_and_negative_controls() {
        let base = PreparePartyInput {
            party_id: "p1".to_string(),
            status: "active".to_string(),
            leader_id: 2.0,
            member_ids: vec![1.0, 2.0],
            party_min_size: 2.0,
            started_at: 0.0,
            next_resolve_at: 0.0,
            cohesion: None,
            risk: None,
            now_ms: 1000.0,
            current_goal_ver: 2.0,
            next_goal_ver: 1.0,
        };
        let out = prepare_party_commit(&base).expect("valid party commits");
        assert_eq!(out.leader_id, 2.0);
        assert_eq!(out.started_at, 1000.0);
        assert_eq!(out.next_resolve_at, None);
        assert_eq!(out.row_cohesion, 0.65);
        assert_eq!(out.row_risk, 0.25);
        assert!(out.merge_current_goal);

        // Negative control: active party below min size is rejected
        let too_small = PreparePartyInput {
            member_ids: vec![1.0],
            ..base.clone()
        };
        assert!(prepare_party_commit(&too_small).is_none());

        // Positive control: dissolved empty party is allowed for orphan cleanup
        let dissolved = PreparePartyInput {
            status: "dissolved".to_string(),
            member_ids: vec![],
            cohesion: Some(0.0),
            risk: Some(f64::NAN),
            ..base
        };
        let d_out = prepare_party_commit(&dissolved).expect("empty dissolved allowed");
        assert_eq!(d_out.row_cohesion, 0.0);
        assert_eq!(d_out.snapshot_cohesion, 0.0);
        assert!(d_out.row_risk.is_nan());
        assert_eq!(d_out.snapshot_risk, 0.0);
    }

    #[test]
    fn party_index_order_stamp_and_raid_competitors() {
        let mut idx = PartyIndexState::new();
        // Accept p1, p2, p3
        let a1 = idx.accept("p1".into(), "active", 501.0, 7.0, "g1".into(), 25001.0, 11, false);
        assert!(!a1.unchanged && a1.raid_boss_changed && a1.boss_key == 25001.0);
        idx.accept("p2".into(), "active", 511.0, 7.0, "g2".into(), 25001.0, 22, false);
        idx.accept("p3".into(), "hot", 521.0, 8.0, "g1".into(), 25001.0, 33, false);

        // Duplicate stamp returns unchanged
        let dup = idx.accept("p1".into(), "active", 501.0, 7.0, "g1".into(), 25001.0, 11, true);
        assert!(dup.unchanged);

        assert_eq!(idx.active_by_objective_clan(7.0), vec!["p1", "p2"]);
        assert_eq!(idx.active_by_goal_key("g1"), vec!["p1"]);
        assert_eq!(idx.active_by_leaders(&[511.0, 501.0, 0.0, f64::NAN]), vec!["p1", "p2"]);
        assert_eq!(idx.active_by_ids(&["p2".into(), "p3".into(), "p1".into()]), vec!["p1", "p2"]);

        // Re-accept p1 moves it to the end of order
        let moved = idx.accept("p1".into(), "active", 501.0, 7.0, "g1".into(), 25001.0, 12, true);
        assert!(!moved.unchanged && !moved.raid_boss_changed);
        assert_eq!(idx.active_by_objective_clan(7.0), vec!["p2", "p1"]);
        assert_eq!(idx.raid_competitors(25001.0, "active", Some("p2")), vec!["p1"]);
        assert_eq!(idx.raid_competitors(25001.0, "hot", None), vec!["p3"]);
        assert_eq!(idx.raid_competitors(f64::NAN, "active", None), Vec::<String>::new());

        // Dissolving p3 removes it from hot competitors
        let dis = idx.accept("p3".into(), "dissolved", 521.0, 8.0, "g1".into(), 25001.0, 34, true);
        assert!(!dis.live_status);
        assert!(idx.raid_competitors(25001.0, "hot", None).is_empty());

        // Skipped write rate-limiting
        assert!(idx.record_skipped_write("roster_size".into(), 1000.0).is_none());
        assert_eq!(
            idx.record_skipped_write("db_not_ready".into(), 65_000.0),
            Some("roster_size:1|db_not_ready:1".to_string())
        );
    }

    #[test]
    fn party_trace_events_formed_joined_dissolved_and_raid() {
        let p_new = PartyTraceSnapshot {
            party_id: "p1".into(),
            status: "active".into(),
            revision: 0.0,
            leader_id: 10.0,
            member_ids: vec![10.0, 11.0],
            spot_id: Some("cruma".into()),
            objective_reason: Some("farm".into()),
            party_break_reason: None,
            raid_encounter_status: None,
            raid_boss_npc_id: 0.0,
        };
        let formed = compute_party_trace_events(None, &p_new);
        assert_eq!(formed.len(), 1);
        assert_eq!(formed[0].phase, "formed");

        let p_joined = PartyTraceSnapshot {
            revision: 1.0,
            member_ids: vec![10.0, 11.0, 12.0],
            raid_encounter_status: Some("defeated".into()),
            raid_boss_npc_id: 25001.0,
            ..p_new.clone()
        };
        let joined = compute_party_trace_events(Some(&p_new), &p_joined);
        assert_eq!(joined.len(), 2);
        assert_eq!(joined[0].phase, "joined");
        assert_eq!(joined[0].bot, 12.0);
        assert_eq!(joined[1].kind, "raid");
        assert_eq!(joined[1].npc_id, Some(25001.0));

        let p_dissolved = PartyTraceSnapshot {
            status: "dissolved".into(),
            party_break_reason: Some("timeout".into()),
            ..p_joined.clone()
        };
        let dissolved = compute_party_trace_events(Some(&p_joined), &p_dissolved);
        assert_eq!(dissolved.len(), 1);
        assert_eq!(dissolved[0].phase, "dissolved");
        assert_eq!(dissolved[0].outcome.as_deref(), Some("dissolved"));
    }

    #[test]
    fn retention_planner_options_and_round_robin_cycle() {
        let opts = normalize_retention_options(
            Some(&RetentionOptionsInput {
                timestamp: 2_000_000_000_000.0,
                batch_size: 0.0,
                activity_retention_ms: f64::NAN,
                activity_rows_per_pair: 5.0,
                activity_max_rows: f64::INFINITY,
                audit_retention_ms: 1000.0,
                tool_outcome_max_rows: 1000.0,
                llm_turn_max_rows: 1000.0,
                stale_llm_turn_ms: 1000.0,
                compacted_conversation_retention_ms: 1000.0,
                conversation_max_uncompacted_rows: 64.0,
            }),
            999.0,
        );
        assert_eq!(opts.batch_size, 1.0); // clamped from 0 to min 1
        assert_eq!(opts.activity_retention_ms, DEFAULT_ACTIVITY_RETENTION_MS); // NaN fallback
        assert_eq!(opts.activity_rows_per_pair, 16.0); // clamped to min 16
        assert_eq!(opts.activity_max_rows, DEFAULT_ACTIVITY_MAX_ROWS); // Infinity fallback

        let mut planner = RetentionPlanner::new(&["raid_defeated".into(), "pvp_encounter".into()]);
        assert_eq!(planner.policy_names().len(), 10);
        assert!(planner.begin_policy("unknown", opts).is_err());

        // Drive age policy
        let step = planner.begin_policy("activity_age", opts).unwrap();
        let tok = match step {
            RetentionStepResult::Query { token, params, read, .. } => {
                assert!(!read);
                assert_eq!(params.len(), 2);
                token
            }
            _ => panic!("expected query"),
        };
        assert!(planner.advance(tok + 99, RetentionDbResult::default()).is_err());
        let done = planner
            .advance(
                tok,
                RetentionDbResult {
                    affected_rows: 2.0,
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(
            done,
            RetentionStepResult::Done {
                policy: "activity_age".into(),
                rows_removed: 2.0,
                more: false,
            }
        );

        // Drive full 10-policy round-robin with one unfinished then clean pass
        planner.reset();
        for i in 0..10 {
            let b = planner.finish_next_batch(0.0, i == 3);
            assert_eq!(b.cycle_complete, false);
        }
        for i in 0..10 {
            let b = planner.finish_next_batch(0.0, false);
            assert_eq!(b.cycle_complete, i == 9);
        }
    }

    #[test]
    fn population_status_formatting_and_summary_edge_cases() {
        let near = format_near_text(&NearTextInput {
            near_facts: vec![
                KvNum { key: "bag".into(), val: 2.0 },
                KvNum { key: "money".into(), val: 5.0 },
                KvNum { key: "goal_failed".into(), val: 3.0 },
            ],
            accepted: 4.0,
            refused: 1.0,
            dropped: 0.0,
            lines_stale: 2.0,
            near_overflow: 7.0,
        });
        assert_eq!(
            near,
            "nearFacts=2/0/0/0/0/0/0/0 nearRaises=8 nearDecisions=4/1/0/2 nearRaiseOver=7"
        );

        let busy_empty = format_worker_busy_text(&WorkerBusyInput {
            active_ms: 0.0,
            idle_ms: 0.0,
            has_due: false,
            ..Default::default()
        });
        assert_eq!(busy_empty, "workerElu=- workerEluMax=- workerLag=- workerDue=-");

        let busy_active = format_worker_busy_text(&WorkerBusyInput {
            active_ms: 1.0,
            idle_ms: 3.0,
            max_elu: 0.5,
            lag_ms: -0.2,
            has_due: true,
            due_p50_ms: 10.0,
            due_p99_ms: 25.0,
            due_max_ms: 40.0,
            due_max_bot_id: 77.0,
        });
        assert_eq!(
            busy_active,
            "workerElu=0.25 workerEluMax=0.50 workerLag=0ms workerDue=10/25/40ms@77"
        );

        // Decision text with NaN safety on top() sorting
        let dec = format_decision_text(&DecisionTextInput {
            has_worker_situations: true,
            worker_situations: SituationsSideInput {
                raised: vec![
                    KvNum { key: "a".into(), val: f64::NAN },
                    KvNum { key: "b".into(), val: 2.0 },
                    KvNum { key: "c".into(), val: 2.0 },
                ],
                unwoken: vec![KvNum { key: "party:form".into(), val: 3.0 }],
                ..Default::default()
            },
            ..Default::default()
        });
        assert!(dec.contains("situations=raised:"));
        assert!(dec.contains("party:unwoken:form:3"));

        // Summary farm capacity + money packet missing + db top-3
        let summary = build_summary(&SummaryBuildInput {
            hot: 10.0,
            money_packet_missing_total: 12.0,
            last_money_packet_missing: 9.0,
            farm_spots: vec![
                FarmSpotSample { spot_id: "s1".into(), present: 5.0, capacity: 3.0 },
                FarmSpotSample { spot_id: "s2".into(), present: 2.0, capacity: 4.0 },
            ],
            db_over_budget: vec![
                OverBudgetOpEntry { operation: "b".into(), count: 2.0, max_ms: 20.0 },
                OverBudgetOpEntry { operation: "a".into(), count: 2.0, max_ms: 15.0 },
                OverBudgetOpEntry { operation: "c".into(), count: 5.0, max_ms: 30.0 },
                OverBudgetOpEntry { operation: "d".into(), count: 1.0, max_ms: 12.0 },
            ],
            heaps_text: "main:1/2/3/4/-/-/-".into(),
            ..Default::default()
        });
        assert_eq!(summary.money_packet_missing, 3.0);
        assert!(summary.line.contains("moneyPacketMissing=3 "));
        assert!(summary.line.contains("farmCapacity=2/1/5/2 farmWorst=s1:5/3 "));
        assert!(summary.line.contains("dbOverBudget=c:5:30ms|a:2:15ms|b:2:20ms "));
    }
}
