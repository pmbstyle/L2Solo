#![forbid(unsafe_code)]
//! Pure-safe Rust domain kernels & stateful orchestration machines for
//! `OpportunisticRaidDirector` and `HotPartyLifecycle`.

use crate::{clamp, f64_cmp_asc, f64_cmp_desc, js_max, js_min};
use std::collections::{HashMap, HashSet, VecDeque};

pub const ROSTER_SIZE: usize = 9;
pub const LAST_KNOWN_META_LIMIT: usize = 4096;
pub const BOSS_CURSOR_LIMIT: usize = 256;
pub const LIMITS_HYDRATED_BOTS: usize = 72;
pub const LIMITS_SOCIAL_CHECKS: usize = 288;
pub const LIMITS_FORECAST_CPU_MS: f64 = 120.0;
pub const LIMITS_FORECAST_WINDOW_MS: f64 = 60_000.0;
pub const LIMITS_FORECAST_GAP_MS: f64 = 5_000.0;
pub const LIMITS_WORKER_LAG_MAX_MS: f64 = 120.0;
pub const LIMITS_WORKER_BUSY_MAX: f64 = 0.9;
pub const RAID_STALL_TIMEOUT_MS: f64 = 8.0 * 60_000.0;
pub const RAID_FAILURE_RETREAT_MS: f64 = 15_000.0;

#[inline]
pub fn to_id_i64(v: f64) -> i64 {
    if v.is_finite() {
        v.trunc() as i64
    } else {
        0
    }
}

#[inline]
fn clean_nonneg(v: f64) -> f64 {
    if v.is_finite() && v > 0.0 {
        v
    } else {
        0.0
    }
}

// ---------------------------------------------------------------------------
// Deterministic O(1)-amortized LRU Map matching JS `Map` delete+set eviction
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct LruMap<K, V> {
    cap: usize,
    seq: u64,
    order: VecDeque<(K, u64)>,
    map: HashMap<K, (V, u64)>,
}

impl<K, V> LruMap<K, V>
where
    K: Eq + std::hash::Hash + Clone,
    V: Clone,
{
    pub fn new(cap: usize) -> Self {
        Self {
            cap: cap.max(1),
            seq: 0,
            order: VecDeque::new(),
            map: HashMap::new(),
        }
    }

    pub fn clear(&mut self) {
        self.seq = 0;
        self.order.clear();
        self.map.clear();
    }

    pub fn get(&self, key: &K) -> Option<&V> {
        self.map.get(key).map(|(v, _)| v)
    }

    pub fn insert(&mut self, key: K, val: V) {
        self.seq = self.seq.saturating_add(1);
        let s = self.seq;
        self.map.insert(key.clone(), (val, s));
        self.order.push_back((key, s));
        while self.map.len() > self.cap {
            let Some((old_k, old_s)) = self.order.pop_front() else {
                break;
            };
            if self.map.get(&old_k).is_some_and(|(_, cur_s)| *cur_s == old_s) {
                self.map.remove(&old_k);
            }
        }
        if self.order.len() > self.cap.saturating_mul(2).saturating_add(64) {
            let map_ref = &self.map;
            self.order
                .retain(|(k, entry_s)| map_ref.get(k).is_some_and(|(_, cur_s)| cur_s == entry_s));
        }
    }

    pub fn snapshot_map(&self) -> HashMap<K, V> {
        self.map
            .iter()
            .map(|(k, (v, _))| (k.clone(), v.clone()))
            .collect()
    }
}

// ---------------------------------------------------------------------------
// OpportunisticRaidDirector Stateful Machine
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct PoolMemberMeta {
    pub level: f64,
    pub class_id: i64,
    pub role: String,
    pub ready: bool,
    pub has_cash: bool,
    pub gear_sig: String,
}

#[derive(Debug, Clone)]
pub struct ArmFailureEntry {
    pub id: i64,
    pub level: f64,
    pub class_id: i64,
    pub role: String,
    pub ready: bool,
    pub has_cash: bool,
    pub gear_sig: String,
    pub cooldown_until: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CpuBudgetState {
    pub available_ms: f64,
    pub debt_ms: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FinishSearchStepOut {
    pub record_counters: bool,
    pub trace_reason: String,
    pub needs_arm_failure: bool,
    pub pending_rosters: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PulseBudgetCheckOut {
    pub proceed: bool,
    pub load_deferral: bool,
    pub deferred_search: bool,
    pub available_ms: f64,
    pub debt_ms: f64,
    pub next_forecast_at: f64,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ForecastBudgetConsumeOut {
    pub available_ms: f64,
    pub debt_ms: f64,
    pub next_forecast_at: f64,
    pub cpu_exhausted: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OrderedQueue {
    pub ids: Vec<i64>,
    pub priority: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EndDrainOut {
    pub action: String, // "none" | "complete_mid_wake" | "complete" | "no_candidates" | "no_roster"
    pub pending_rosters: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EncounterProgress {
    pub started_at: f64,
    pub progress_at: f64,
    pub hp: f64,
    pub prepared: bool,
    pub minions: HashMap<i64, f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MinionSnap {
    pub id: i64,
    pub hp: f64,
    pub max_hp: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProgressSummary {
    pub started_at: f64,
    pub progress_at: f64,
    pub hp: f64,
    pub prepared: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BossChoiceItem {
    pub index: usize,
    pub template_id: i64,
    pub avg_level: f64,
    pub score: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BossChoicesOut {
    pub key: String,
    pub offset: usize,
    pub ordered_indices: Vec<usize>,
}

#[derive(Debug, Clone)]
pub struct RaidDirectorState {
    pub pool_meta: HashMap<i64, PoolMemberMeta>,
    pub last_known_meta: LruMap<i64, PoolMemberMeta>,
    pub meta_at_failure: Option<HashMap<i64, PoolMemberMeta>>,
    pub ready_pool_ids: HashSet<i64>,
    pub changed_since_failure: HashSet<i64>,
    pub changed_keystones: HashSet<i64>,
    pub keystones_at_failure: Option<(u32, u32)>,
    pub pool_at_failure: Option<u32>,
    pub failure_status: Option<String>,
    pub due: Option<String>,
    pub draining: bool,
    pub pacing_at: f64,
    pub last_formed_at: f64,
    pub next_cooldown_wake_at: f64,
    pub last_pulse_at: f64,
    pub next_forecast_at: f64,
    pub forecast_cpu_tokens: f64,
    pub forecast_cpu_at: Option<f64>,
    pub boss_cursors: LruMap<String, usize>,
    pub unreachable_bosses: HashSet<i64>,
    pub placement_failures: HashMap<String, u32>,
    pub encounters: HashMap<String, EncounterProgress>,
    pub deferred_rosters: Vec<Vec<i64>>,
    pub roster_cursor: usize,
    pub roster_window_cursor: usize,
}

impl Default for RaidDirectorState {
    fn default() -> Self {
        Self::new()
    }
}

impl RaidDirectorState {
    pub fn new() -> Self {
        Self {
            pool_meta: HashMap::new(),
            last_known_meta: LruMap::new(LAST_KNOWN_META_LIMIT),
            meta_at_failure: None,
            ready_pool_ids: HashSet::new(),
            changed_since_failure: HashSet::new(),
            changed_keystones: HashSet::new(),
            keystones_at_failure: None,
            pool_at_failure: None,
            failure_status: None,
            due: None,
            draining: false,
            pacing_at: 0.0,
            last_formed_at: 0.0,
            next_cooldown_wake_at: 0.0,
            last_pulse_at: 0.0,
            next_forecast_at: 0.0,
            forecast_cpu_tokens: LIMITS_FORECAST_CPU_MS,
            forecast_cpu_at: None,
            boss_cursors: LruMap::new(BOSS_CURSOR_LIMIT),
            unreachable_bosses: HashSet::new(),
            placement_failures: HashMap::new(),
            encounters: HashMap::new(),
            deferred_rosters: Vec::new(),
            roster_cursor: 0,
            roster_window_cursor: 0,
        }
    }

    pub fn wake(&mut self, reason: &str, active: bool) {
        if !active {
            return;
        }
        if self.due.is_none() {
            self.due = Some(reason.to_string());
        }
        self.pool_at_failure = None;
        self.failure_status = None;
        self.meta_at_failure = None;
        self.keystones_at_failure = None;
        self.pool_meta.clear();
        self.ready_pool_ids.clear();
        self.changed_since_failure.clear();
        self.changed_keystones.clear();
        self.next_cooldown_wake_at = 0.0;
        self.draining = false;
    }

    pub fn reset_world(&mut self, active: bool) {
        self.wake("start", active);
        self.pool_meta.clear();
        self.last_known_meta.clear();
        self.last_pulse_at = 0.0;
        self.deferred_rosters.clear();
    }

    pub fn stop(&mut self) {
        self.pool_meta.clear();
        self.last_known_meta.clear();
        self.encounters.clear();
        self.unreachable_bosses.clear();
        self.placement_failures.clear();
        self.due = None;
        self.pacing_at = 0.0;
        self.pool_at_failure = None;
        self.failure_status = None;
        self.meta_at_failure = None;
        self.keystones_at_failure = None;
        self.ready_pool_ids.clear();
        self.changed_since_failure.clear();
        self.changed_keystones.clear();
        self.next_cooldown_wake_at = 0.0;
        self.last_pulse_at = 0.0;
        self.draining = false;
        self.deferred_rosters.clear();
    }

    fn qualifies_keystone_wake(
        &self,
        next: &PoolMemberMeta,
        baseline: Option<&PoolMemberMeta>,
    ) -> bool {
        if next.role != "tank" && next.role != "healer" {
            return false;
        }
        if !matches!(
            self.failure_status.as_deref(),
            Some("no_candidates" | "no_roster")
        ) {
            return false;
        }
        let Some(base) = baseline else {
            return true;
        };
        if base.ready && base.role == next.role {
            return false;
        }
        let existing_count = match (self.keystones_at_failure, next.role.as_str()) {
            (Some((tanks, _)), "tank") => tanks,
            (Some((_, healers)), "healer") => healers,
            _ => 0,
        };
        let scarce = existing_count < 2;
        let capability_upgrade = base.gear_sig != next.gear_sig
            || next.level > base.level
            || base.class_id != next.class_id
            || base.role != next.role;
        scarce || capability_upgrade
    }

    #[allow(clippy::too_many_arguments)]
    pub fn step_pool_publication_unchanged(
        &mut self,
        id: i64,
        pool_size: u32,
        level: f64,
        class_id: i64,
        has_cash: bool,
        gear_sig: &str,
        cooldown_until: f64,
        clock: f64,
        active: bool,
    ) -> (bool, bool) {
        let Some(paf) = self.pool_at_failure else {
            return (false, false);
        };
        let Some(prev) = self.pool_meta.get(&id) else {
            return (false, false);
        };
        if prev.level != level
            || prev.class_id != class_id
            || prev.gear_sig != gear_sig
            || prev.has_cash != has_cash
        {
            return (false, false);
        }
        let ready = prev.ready;
        if (pool_size as usize) >= (paf as usize) + ROSTER_SIZE {
            self.wake("raid_opportunity", active);
            return (true, true);
        }
        if !ready {
            self.ready_pool_ids.remove(&id);
            self.changed_since_failure.remove(&id);
            self.changed_keystones.remove(&id);
            return (true, false);
        }
        if cooldown_until > clock {
            self.ready_pool_ids.remove(&id);
            self.changed_since_failure.remove(&id);
            self.changed_keystones.remove(&id);
            if self.next_cooldown_wake_at == 0.0 || cooldown_until < self.next_cooldown_wake_at {
                self.next_cooldown_wake_at = cooldown_until;
            }
            return (true, false);
        }
        self.ready_pool_ids.insert(id);
        if self.ready_pool_ids.len() >= ROSTER_SIZE
            && (self.changed_since_failure.len() >= ROSTER_SIZE
                || !self.changed_keystones.is_empty())
        {
            self.wake("raid_opportunity", active);
            return (true, true);
        }
        (true, false)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn commit_pool_publication_meta(
        &mut self,
        id: i64,
        pool_size: u32,
        level: f64,
        class_id: i64,
        has_cash: bool,
        gear_sig: &str,
        role: &str,
        ready: bool,
        cooldown_until: f64,
        clock: f64,
        active: bool,
    ) -> bool {
        let next = PoolMemberMeta {
            level,
            class_id,
            role: role.to_string(),
            ready,
            has_cash,
            gear_sig: gear_sig.to_string(),
        };
        self.pool_meta.insert(id, next.clone());
        self.last_known_meta.insert(id, next.clone());
        if let Some(paf) = self.pool_at_failure {
            if (pool_size as usize) >= (paf as usize) + ROSTER_SIZE {
                self.wake("raid_opportunity", active);
                return true;
            }
        }
        if !next.ready {
            self.ready_pool_ids.remove(&id);
            self.changed_since_failure.remove(&id);
            self.changed_keystones.remove(&id);
            return false;
        }
        if cooldown_until > clock {
            self.ready_pool_ids.remove(&id);
            self.changed_since_failure.remove(&id);
            self.changed_keystones.remove(&id);
            if self.next_cooldown_wake_at == 0.0 || cooldown_until < self.next_cooldown_wake_at {
                self.next_cooldown_wake_at = cooldown_until;
            }
            return false;
        }
        self.ready_pool_ids.insert(id);
        let baseline = self.meta_at_failure.as_ref().and_then(|m| m.get(&id));
        let progressed = match baseline {
            None => true,
            Some(b) => {
                !b.ready
                    || next.level > b.level
                    || next.class_id != b.class_id
                    || next.role != b.role
                    || next.gear_sig != b.gear_sig
            }
        };
        if progressed {
            self.changed_since_failure.insert(id);
            if self.qualifies_keystone_wake(&next, baseline) {
                self.changed_keystones.insert(id);
            } else {
                self.changed_keystones.remove(&id);
            }
        } else {
            self.changed_since_failure.remove(&id);
            self.changed_keystones.remove(&id);
        }
        if self.ready_pool_ids.len() >= ROSTER_SIZE
            && (self.changed_since_failure.len() >= ROSTER_SIZE
                || !self.changed_keystones.is_empty())
        {
            self.wake("raid_opportunity", active);
            return true;
        }
        false
    }

    pub fn on_pool_removal(&mut self, id: i64) {
        if self.pool_at_failure.is_none() {
            return;
        }
        self.pool_meta.remove(&id);
        self.ready_pool_ids.remove(&id);
        self.changed_since_failure.remove(&id);
        self.changed_keystones.remove(&id);
    }

    pub fn arm_failure_state(&mut self, status: &str, timestamp: f64, entries: &[ArmFailureEntry]) {
        self.pool_at_failure = Some(entries.len() as u32);
        self.failure_status = Some(status.to_string());
        self.pool_meta.clear();
        self.ready_pool_ids.clear();
        self.changed_since_failure.clear();
        self.changed_keystones.clear();
        let mut tanks = 0u32;
        let mut healers = 0u32;
        let mut earliest = 0.0f64;
        for entry in entries {
            let meta = PoolMemberMeta {
                level: entry.level,
                class_id: entry.class_id,
                role: entry.role.clone(),
                ready: entry.ready,
                has_cash: entry.has_cash,
                gear_sig: entry.gear_sig.clone(),
            };
            self.pool_meta.insert(entry.id, meta.clone());
            self.last_known_meta.insert(entry.id, meta);
            if !entry.ready {
                continue;
            }
            if entry.cooldown_until > timestamp {
                if earliest == 0.0 || entry.cooldown_until < earliest {
                    earliest = entry.cooldown_until;
                }
            } else {
                self.ready_pool_ids.insert(entry.id);
                if entry.role == "tank" {
                    tanks += 1;
                } else if entry.role == "healer" {
                    healers += 1;
                }
            }
        }
        self.meta_at_failure = Some(self.last_known_meta.snapshot_map());
        self.keystones_at_failure = Some((tanks, healers));
        self.next_cooldown_wake_at = earliest;
    }

    pub fn finish_search_step(
        &mut self,
        status: &str,
        has_pending_search: bool,
    ) -> FinishSearchStepOut {
        let record_counters = status != "interrupted" || has_pending_search;
        let trace_reason = self.due.clone().unwrap_or_default();
        let cut = matches!(status, "busy" | "forecast_cpu_budget");
        if cut {
            self.draining = true;
        }
        let mut needs_arm_failure = false;
        if !cut || self.deferred_rosters.is_empty() {
            self.due = None;
            self.draining = false;
            if !matches!(status, "formed" | "preparing" | "interrupted") {
                needs_arm_failure = true;
            }
        }
        FinishSearchStepOut {
            record_counters,
            trace_reason,
            needs_arm_failure,
            pending_rosters: self.deferred_rosters.len() as u32,
        }
    }

    pub fn retire_roster(&mut self, ids: &[i64]) -> u32 {
        self.deferred_rosters.retain(|row| row.as_slice() != ids);
        self.deferred_rosters.len() as u32
    }

    pub fn replace_deferred_roster(&mut self, old_ids: &[i64], new_ids: &[i64]) -> u32 {
        for row in &mut self.deferred_rosters {
            if row.as_slice() == old_ids {
                *row = new_ids.to_vec();
            }
        }
        self.deferred_rosters.len() as u32
    }

    pub fn refill_forecast_budget(&mut self, timestamp: f64) -> CpuBudgetState {
        if self.forecast_cpu_at.is_none() {
            self.forecast_cpu_at = Some(timestamp);
        }
        let base_at = self.forecast_cpu_at.unwrap_or(timestamp);
        let windows = js_max(
            0.0,
            ((timestamp - base_at) / LIMITS_FORECAST_WINDOW_MS).floor(),
        );
        self.forecast_cpu_tokens = js_min(
            LIMITS_FORECAST_CPU_MS,
            self.forecast_cpu_tokens + windows * LIMITS_FORECAST_CPU_MS,
        );
        self.forecast_cpu_at = Some(base_at + windows * LIMITS_FORECAST_WINDOW_MS);
        CpuBudgetState {
            available_ms: js_max(0.0, self.forecast_cpu_tokens),
            debt_ms: js_max(0.0, -self.forecast_cpu_tokens),
        }
    }

    pub fn forecast_admission(
        &mut self,
        timestamp: f64,
        can_work: bool,
        pressure_ready: bool,
        lag_ms: f64,
        utilization: f64,
        no_pending_goals: bool,
    ) -> bool {
        let allowed = can_work
            && pressure_ready
            && lag_ms < LIMITS_WORKER_LAG_MAX_MS
            && utilization < LIMITS_WORKER_BUSY_MAX
            && no_pending_goals;
        if !allowed {
            self.next_forecast_at = timestamp + LIMITS_FORECAST_GAP_MS;
        }
        allowed
    }

    pub fn consume_forecast_budget(
        &mut self,
        work_ms: f64,
        utilization: f64,
        lag_ms: f64,
        now_ts: f64,
    ) -> ForecastBudgetConsumeOut {
        let work = clean_nonneg(work_ms);
        self.forecast_cpu_tokens -= work;
        let budget = self.refill_forecast_budget(now_ts);
        let spacing = js_max(
            LIMITS_FORECAST_GAP_MS,
            work * LIMITS_FORECAST_WINDOW_MS / LIMITS_FORECAST_CPU_MS,
        );
        let slow = if utilization >= 0.75 || lag_ms >= 60.0 {
            2.0
        } else {
            1.0
        };
        self.next_forecast_at = now_ts + (spacing * slow).ceil();
        ForecastBudgetConsumeOut {
            available_ms: budget.available_ms,
            debt_ms: budget.debt_ms,
            next_forecast_at: self.next_forecast_at,
            cpu_exhausted: self.forecast_cpu_tokens <= 0.0,
        }
    }

    pub fn pre_pulse_check(
        &mut self,
        timestamp: f64,
        active: bool,
        interval_ms: f64,
        admitted_objective_count: u32,
        max_parties: u32,
    ) -> bool {
        self.last_pulse_at = timestamp;
        if self.pacing_at != 0.0 && timestamp >= self.pacing_at {
            self.pacing_at = 0.0;
            self.wake("pacing_end", active);
        }
        if self.pool_at_failure.is_some()
            && self.next_cooldown_wake_at != 0.0
            && timestamp >= self.next_cooldown_wake_at
        {
            self.next_cooldown_wake_at = 0.0;
            self.wake("raid_opportunity", active);
        }
        if self.due.is_none() || timestamp < self.next_forecast_at {
            return false;
        }
        if timestamp - self.last_formed_at < interval_ms {
            self.pacing_at = self.last_formed_at + interval_ms;
            self.due = None;
            return false;
        }
        if admitted_objective_count >= max_parties {
            self.due = None;
            return false;
        }
        true
    }

    #[allow(clippy::too_many_arguments)]
    pub fn pulse_admit_and_budget(
        &mut self,
        timestamp: f64,
        has_pending_search: bool,
        can_work: bool,
        pressure_ready: bool,
        lag_ms: f64,
        utilization: f64,
        no_pending_goals: bool,
    ) -> PulseBudgetCheckOut {
        if !self.forecast_admission(
            timestamp,
            can_work,
            pressure_ready,
            lag_ms,
            utilization,
            no_pending_goals,
        ) {
            return PulseBudgetCheckOut {
                proceed: false,
                load_deferral: true,
                deferred_search: false,
                available_ms: js_max(0.0, self.forecast_cpu_tokens),
                debt_ms: js_max(0.0, -self.forecast_cpu_tokens),
                next_forecast_at: self.next_forecast_at,
                reason: Some("raid_worker_busy".to_string()),
            };
        }
        let budget = self.refill_forecast_budget(timestamp);
        if self.forecast_cpu_tokens <= 0.0
            || (!has_pending_search && self.forecast_cpu_tokens < LIMITS_FORECAST_CPU_MS)
        {
            let cpu_at = self.forecast_cpu_at.unwrap_or(timestamp);
            self.next_forecast_at = cpu_at + LIMITS_FORECAST_WINDOW_MS;
            return PulseBudgetCheckOut {
                proceed: false,
                load_deferral: false,
                deferred_search: true,
                available_ms: budget.available_ms,
                debt_ms: budget.debt_ms,
                next_forecast_at: self.next_forecast_at,
                reason: Some("raid_forecast_cpu_rest".to_string()),
            };
        }
        PulseBudgetCheckOut {
            proceed: true,
            load_deferral: false,
            deferred_search: false,
            available_ms: budget.available_ms,
            debt_ms: budget.debt_ms,
            next_forecast_at: self.next_forecast_at,
            reason: None,
        }
    }

    pub fn observe_discovery_shortlist(
        &mut self,
        drain_only: bool,
        has_proposals: bool,
        candidates_len: u32,
    ) -> EndDrainOut {
        if drain_only && !has_proposals {
            self.deferred_rosters.clear();
            if !self.draining {
                // A fresh wake arrived while draining: end this empty drain pass
                // cleanly without arming failure state or swallowing `due`.
                if self.due.is_none() {
                    self.due = Some("raid_opportunity".to_string());
                }
                return EndDrainOut {
                    action: "complete_mid_wake".to_string(),
                    pending_rosters: 0,
                };
            }
            return EndDrainOut {
                action: "complete".to_string(),
                pending_rosters: 0,
            };
        }
        if (candidates_len as usize) < ROSTER_SIZE {
            self.deferred_rosters.clear();
            return EndDrainOut {
                action: "no_candidates".to_string(),
                pending_rosters: 0,
            };
        }
        if !has_proposals {
            self.deferred_rosters.clear();
            return EndDrainOut {
                action: "no_roster".to_string(),
                pending_rosters: 0,
            };
        }
        EndDrainOut {
            action: "none".to_string(),
            pending_rosters: self.deferred_rosters.len() as u32,
        }
    }

    pub fn order_discovery_queues(
        &mut self,
        proposals: Vec<Vec<i64>>,
        priority_ids: Option<&[i64]>,
    ) -> Vec<OrderedQueue> {
        self.roster_window_cursor = (self.roster_window_cursor + 1) % 3;
        self.deferred_rosters = proposals.clone();
        if proposals.is_empty() {
            return Vec::new();
        }
        let start = if priority_ids.is_some() {
            self.roster_cursor % proposals.len()
        } else {
            0
        };
        let mut ordered: Vec<Vec<i64>> = Vec::with_capacity(proposals.len());
        ordered.extend(proposals[start..].iter().cloned());
        ordered.extend(proposals[..start].iter().cloned());
        self.roster_cursor = start + 1;
        if let Some(p_ids) = priority_ids {
            if let Some(idx) = ordered.iter().position(|r| r.as_slice() == p_ids) {
                if idx > 0 {
                    let item = ordered.remove(idx);
                    ordered.insert(0, item);
                }
            }
        }
        ordered
            .into_iter()
            .map(|ids| {
                let is_prio = priority_ids.is_some_and(|p| p == ids.as_slice());
                OrderedQueue {
                    ids,
                    priority: is_prio,
                }
            })
            .collect()
    }

    pub fn rank_and_rotate_boss_choices(
        &self,
        key: &str,
        mut items: Vec<BossChoiceItem>,
    ) -> BossChoicesOut {
        items.sort_by(|a, b| {
            f64_cmp_asc(a.score, b.score)
                .then_with(|| f64_cmp_asc(a.avg_level, b.avg_level))
                .then_with(|| a.template_id.cmp(&b.template_id))
        });
        let len = items.len();
        let offset = if len == 0 {
            0
        } else {
            self.boss_cursors.get(&key.to_string()).copied().unwrap_or(0) % len
        };
        let mut ordered_indices = Vec::with_capacity(len);
        for item in &items[offset..] {
            ordered_indices.push(item.index);
        }
        for item in &items[..offset] {
            ordered_indices.push(item.index);
        }
        BossChoicesOut {
            key: key.to_string(),
            offset,
            ordered_indices,
        }
    }

    pub fn update_boss_cursor(&mut self, key: &str, offset: usize, cursor: usize, len: usize) {
        let val = (offset + cursor) % len.max(1);
        self.boss_cursors.insert(key.to_string(), val);
    }

    pub fn observe_progress(
        &mut self,
        party_id: &str,
        hot_started_at: f64,
        boss_hp: f64,
        minions: &[MinionSnap],
        landed_support_ats: &[f64],
        any_prepared: bool,
        timestamp: f64,
    ) -> ProgressSummary {
        let entry = self
            .encounters
            .entry(party_id.to_string())
            .or_insert_with(|| EncounterProgress {
                started_at: if hot_started_at.is_finite() && hot_started_at != 0.0 {
                    hot_started_at
                } else {
                    timestamp
                },
                progress_at: timestamp,
                hp: boss_hp,
                prepared: false,
                minions: HashMap::new(),
            });
        if boss_hp < entry.hp {
            entry.hp = boss_hp;
            entry.progress_at = timestamp;
        }
        let mut present = HashSet::with_capacity(minions.len());
        for m in minions {
            present.insert(m.id);
            let before = entry.minions.get(&m.id).copied();
            if m.hp < before.unwrap_or(m.max_hp) {
                entry.progress_at = timestamp;
            }
            entry.minions.insert(m.id, js_min(before.unwrap_or(m.hp), m.hp));
        }
        let mut missing_ids = Vec::new();
        for (&id, &hp) in &entry.minions {
            if !present.contains(&id) {
                if hp > 0.0 {
                    entry.progress_at = timestamp;
                }
                missing_ids.push(id);
            }
        }
        for id in missing_ids {
            entry.minions.remove(&id);
        }
        if !entry.prepared {
            for &at in landed_support_ats {
                if at >= entry.started_at && at <= timestamp {
                    entry.progress_at = js_max(entry.progress_at, at);
                }
            }
        }
        if any_prepared {
            entry.prepared = true;
        }
        ProgressSummary {
            started_at: entry.started_at,
            progress_at: entry.progress_at,
            hp: entry.hp,
            prepared: entry.prepared,
        }
    }

    pub fn prune_party_tracking(&mut self, kept_ids: &[String]) {
        let kept: HashSet<&str> = kept_ids.iter().map(String::as_str).collect();
        self.encounters.retain(|k, _| kept.contains(k.as_str()));
        self.placement_failures
            .retain(|k, _| kept.contains(k.as_str()));
    }

    pub fn record_placement_failure(&mut self, party_id: &str, boss_template_id: i64) -> (u32, bool) {
        let count = self
            .placement_failures
            .get(party_id)
            .copied()
            .unwrap_or(0)
            + 1;
        self.placement_failures.insert(party_id.to_string(), count);
        let unreachable = count >= 3;
        if unreachable {
            self.unreachable_bosses.insert(boss_template_id);
        }
        (count, unreachable)
    }

    pub fn clear_placement_failure(&mut self, party_id: &str) {
        self.placement_failures.remove(party_id);
    }
}

// ---------------------------------------------------------------------------
// Pure Stateless Kernels for OpportunisticRaidDirector
// ---------------------------------------------------------------------------

pub fn room_available(
    spot_avg_level: f64,
    catalog_avg_levels: &[f64],
    catalog_template_ids: &[i64],
    alive_ids: &[i64],
    claimed_ids: &[i64],
    alive_fraction: f64,
) -> bool {
    let band = (spot_avg_level / 10.0).floor();
    let alive: HashSet<i64> = alive_ids.iter().copied().collect();
    let claimed: HashSet<i64> = claimed_ids.iter().copied().collect();
    let mut peers = 0usize;
    let mut free = 0usize;
    for (&avg, &tid) in catalog_avg_levels.iter().zip(catalog_template_ids.iter()) {
        if (avg / 10.0).floor() == band {
            peers += 1;
            if alive.contains(&tid) && !claimed.contains(&tid) {
                free += 1;
            }
        }
    }
    (free as f64) - 1.0 >= ((peers as f64) * alive_fraction).ceil()
}

#[derive(Debug, Clone)]
pub struct RepairMemberIn {
    pub id: i64,
    pub level: f64,
    pub role: String,
    pub ready: bool,
    pub cooldown_active: bool,
    pub has_aggression: bool,
    pub hydrated: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RepairSurvivingOut {
    pub base_indices: Vec<usize>,
    pub min_level: f64,
    pub max_level: f64,
    pub empty: bool,
}

pub fn filter_repair_surviving_base(
    members: &[RepairMemberIn],
    hydrate_budget: usize,
    hydrate_constrained: bool,
) -> RepairSurvivingOut {
    let mut surviving: Vec<(usize, &RepairMemberIn)> = Vec::new();
    let mut seen = HashSet::new();
    let mut tank_count = 0usize;
    let mut healer_count = 0usize;
    let mut damage_count = 0usize;
    for (idx, m) in members.iter().enumerate() {
        if seen.contains(&m.id) || m.cooldown_active || !m.ready {
            continue;
        }
        match m.role.as_str() {
            "tank" => {
                if tank_count >= 1 || !m.has_aggression {
                    continue;
                }
                tank_count += 1;
            }
            "healer" => {
                if healer_count >= 2 {
                    continue;
                }
                healer_count += 1;
            }
            "damage" => {
                if damage_count >= 6 {
                    continue;
                }
                damage_count += 1;
            }
            _ => continue,
        }
        seen.insert(m.id);
        surviving.push((idx, m));
    }
    let candidate_surviving: Vec<(usize, &RepairMemberIn)> = if hydrate_constrained {
        let mut unhydrated_allowed = hydrate_budget;
        let mut out = Vec::new();
        for item in surviving {
            if item.1.hydrated {
                out.push(item);
            } else if unhydrated_allowed > 0 {
                out.push(item);
                unhydrated_allowed -= 1;
            }
        }
        out
    } else {
        surviving
    };
    if candidate_surviving.is_empty() {
        return RepairSurvivingOut {
            base_indices: Vec::new(),
            min_level: 0.0,
            max_level: 0.0,
            empty: true,
        };
    }
    let anchor_pos = candidate_surviving
        .iter()
        .position(|(_, m)| m.role == "tank")
        .unwrap_or(0);
    let anchor = candidate_surviving[anchor_pos];
    let mut ordered = Vec::with_capacity(candidate_surviving.len());
    ordered.push(anchor);
    for (i, item) in candidate_surviving.iter().enumerate() {
        if i != anchor_pos {
            ordered.push(*item);
        }
    }
    let mut min_level = anchor.1.level;
    let mut max_level = anchor.1.level;
    let mut base_indices = Vec::new();
    for (orig_idx, m) in ordered {
        let next_min = js_min(min_level, m.level);
        let next_max = js_max(max_level, m.level);
        if next_max - next_min > 7.0 {
            continue;
        }
        base_indices.push(orig_idx);
        min_level = next_min;
        max_level = next_max;
    }
    RepairSurvivingOut {
        base_indices,
        min_level,
        max_level,
        empty: false,
    }
}

#[derive(Debug, Clone)]
pub struct RepairRankItem {
    pub index: usize,
    pub id: i64,
    pub hydrated: bool,
    pub in_other_queue_tank: bool,
    pub score: f64,
}

pub fn sort_repair_role_candidates(
    mut items: Vec<RepairRankItem>,
    is_tank: bool,
    prefer_hydrated: bool,
) -> Vec<usize> {
    items.sort_by(|a, b| {
        if prefer_hydrated {
            let hyd_cmp = (b.hydrated as i32).cmp(&(a.hydrated as i32));
            if hyd_cmp != std::cmp::Ordering::Equal {
                return hyd_cmp;
            }
        }
        if is_tank {
            let used_cmp = (a.in_other_queue_tank as i32).cmp(&(b.in_other_queue_tank as i32));
            if used_cmp != std::cmp::Ordering::Equal {
                return used_cmp;
            }
        }
        f64_cmp_desc(a.score, b.score).then_with(|| a.id.cmp(&b.id))
    });
    items.into_iter().map(|i| i.index).collect()
}

pub fn classify_forecast_outcome(
    ready: bool,
    reason: &str,
    reasons: &[String],
    selected_full_forecast: Option<bool>,
    inspected: usize,
    choices_len: usize,
    start_cursor: usize,
    spot_index_in_choices: Option<usize>,
) -> (usize, Option<usize>) {
    let intrinsic = if !ready {
        let list: Vec<&str> = if reasons.is_empty() {
            vec![reason]
        } else {
            reasons.iter().map(String::as_str).collect()
        };
        list.iter().any(|r| {
            matches!(
                *r,
                "raid_composition"
                    | "raid_equipment"
                    | "raid_tank_body"
                    | "raid_tank_shield"
                    | "raid_preparation_mana"
            )
        })
    } else {
        false
    };
    if intrinsic {
        (choices_len, None)
    } else if !ready && selected_full_forecast.is_some() {
        (inspected, None)
    } else {
        (start_cursor + 1, spot_index_in_choices)
    }
}

// ---------------------------------------------------------------------------
// HotPartyLifecycle Pure Kernels
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct PartyMemberReadyIn {
    pub id: i64,
    pub phase: String,
    pub has_account: bool,
    pub activity: String,
    pub wait_combat: bool,
    pub wait_until: f64,
    pub travel: bool,
    pub supply_errand: bool,
    pub warehouse_workflow: bool,
    pub hp: f64,
}

pub fn first_unready_party_member(
    members: &[PartyMemberReadyIn],
    timestamp: f64,
    can_continue: bool,
) -> Option<String> {
    for m in members {
        let tolerated_corpse = can_continue && !(m.hp > 0.0);
        let activity_ok = matches!(m.activity.as_str(), "grouped" | "hunting" | "resting")
            || tolerated_corpse;
        let wait_blocked = m.wait_combat && m.wait_until > timestamp;
        let dead_blocked = !(m.hp > 0.0) && !tolerated_corpse;
        let bad = m.phase != "cold"
            || !m.has_account
            || !activity_ok
            || wait_blocked
            || m.travel
            || m.supply_errand
            || m.warehouse_workflow
            || dead_blocked;
        if !bad {
            continue;
        }
        if m.phase != "cold" {
            return Some(format!("member_{}_not_cold", m.id));
        }
        if !m.has_account {
            return Some(format!("member_{}_missing_account", m.id));
        }
        if !matches!(m.activity.as_str(), "grouped" | "hunting" | "resting") {
            let act = if m.activity.is_empty() {
                "missing"
            } else {
                m.activity.as_str()
            };
            return Some(format!("member_{}_activity_{}", m.id, act));
        }
        if wait_blocked {
            return Some(format!("member_{}_competition_wait", m.id));
        }
        if m.travel {
            return Some(format!("member_{}_traveling", m.id));
        }
        if m.supply_errand {
            return Some(format!("member_{}_supply_errand", m.id));
        }
        if m.warehouse_workflow {
            return Some(format!("member_{}_warehouse", m.id));
        }
        return Some(format!("member_{}_dead", m.id));
    }
    None
}

#[derive(Debug, Clone)]
pub struct CaptureHotRaidHpIn {
    pub boss_template_id: i64,
    pub party_id: String,
    pub has_boss: bool,
    pub boss_hp: f64,
    pub boss_max_hp: f64,
    pub boss_dead: bool,
    pub boss_instance_id: Option<String>,
    pub prev_key: Option<String>,
    pub prev_max_hp: f64,
    pub prev_encounter_mob_max_hp: f64,
    pub prev_encounter_slices: f64,
    pub prev_raid_instance_id: Option<String>,
    pub prev_revision: f64,
    pub prev_winner_party_id: Option<String>,
    pub prev_defeated_at: Option<f64>,
    pub hot_raid_boss_max_hp: f64,
    pub hot_raid_boss_instance_id: Option<String>,
    pub timestamp: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CaptureHotRaidHpOut {
    pub defeated: bool,
    pub key: String,
    pub raid_instance_id: Option<String>,
    pub status: String,
    pub hp: f64,
    pub max_hp: f64,
    pub encounter_at: f64,
    pub encounter_slices: f64,
    pub revision: f64,
    pub updated_at: f64,
    pub winner_party_id: Option<String>,
    pub defeated_at: Option<f64>,
}

pub fn capture_hot_raid_hp(input: &CaptureHotRaidHpIn) -> CaptureHotRaidHpOut {
    let hp = clean_nonneg(input.boss_hp);
    let raw_max = if input.boss_max_hp > 0.0 {
        input.boss_max_hp
    } else if input.prev_max_hp > 0.0 {
        input.prev_max_hp
    } else if input.hot_raid_boss_max_hp > 0.0 {
        input.hot_raid_boss_max_hp
    } else if input.prev_encounter_mob_max_hp > 0.0 {
        input.prev_encounter_mob_max_hp
    } else if hp > 0.0 {
        hp
    } else {
        1.0
    };
    let max_hp = js_max(1.0, raw_max);
    let defeated = !input.has_boss || input.boss_dead || hp <= 0.0;
    let key = input
        .prev_key
        .clone()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("raid:{}", input.boss_template_id));
    let raid_instance_id = input
        .boss_instance_id
        .clone()
        .filter(|s| !s.is_empty())
        .or_else(|| input.prev_raid_instance_id.clone().filter(|s| !s.is_empty()))
        .or_else(|| {
            input
                .hot_raid_boss_instance_id
                .clone()
                .filter(|s| !s.is_empty())
        });
    let winner_party_id = if defeated {
        Some(input.party_id.clone())
    } else {
        input.prev_winner_party_id.clone().filter(|s| !s.is_empty())
    };
    let defeated_at = if defeated {
        Some(input.timestamp)
    } else {
        input.prev_defeated_at
    };
    CaptureHotRaidHpOut {
        defeated,
        key,
        raid_instance_id,
        status: if defeated {
            "defeated".to_string()
        } else {
            "active".to_string()
        },
        hp,
        max_hp,
        encounter_at: input.timestamp,
        encounter_slices: clean_nonneg(input.prev_encounter_slices),
        revision: clean_nonneg(input.prev_revision) + 1.0,
        updated_at: input.timestamp,
        winner_party_id,
        defeated_at,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RaidDeathPlanOut {
    pub remaining_hp_ratio: f64,
    pub continued: bool,
    pub failure_reason: String,
    pub casualty_role: String,
}

pub fn raid_death_plan(
    hp_at_death: f64,
    max_hp_at_death: f64,
    option_reason: Option<&str>,
    disposition: &str,
    inferred_role: &str,
    is_music_fighter: bool,
) -> RaidDeathPlanOut {
    let denom = js_max(1.0, clean_nonneg(max_hp_at_death));
    let ratio = clamp(clean_nonneg(hp_at_death) / denom, 0.0, 1.0);
    let eff_disp = if option_reason.is_some_and(|r| !r.is_empty()) {
        "abort"
    } else {
        disposition
    };
    let continued = eff_disp == "continue";
    let failure_reason = if let Some(r) = option_reason.filter(|r| !r.is_empty()) {
        r.to_string()
    } else if eff_disp == "fail_attrition" {
        "damage_attrition".to_string()
    } else {
        "critical_role_death".to_string()
    };
    let casualty_role = if is_music_fighter {
        "damage".to_string()
    } else {
        inferred_role.to_string()
    };
    RaidDeathPlanOut {
        remaining_hp_ratio: ratio,
        continued,
        failure_reason,
        casualty_role,
    }
}

pub fn continuing_raid_vitals(
    hp: f64,
    max_hp: f64,
    mp: f64,
    max_mp: f64,
    actor_max_hp: f64,
    actor_max_mp: f64,
) -> (f64, f64, bool) {
    let hp_ratio = clamp(hp / js_max(1.0, max_hp), 0.0, 1.0);
    let mp_ratio = clamp(mp / js_max(1.0, max_mp), 0.0, 1.0);
    (actor_max_hp * hp_ratio, actor_max_mp * mp_ratio, !(hp > 0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(level: f64, class_id: i64, role: &str, ready: bool, gear_sig: &str) -> ArmFailureEntry {
        ArmFailureEntry {
            id: 0,
            level,
            class_id,
            role: role.to_string(),
            ready,
            has_cash: true,
            gear_sig: gear_sig.to_string(),
            cooldown_until: 0.0,
        }
    }

    #[test]
    fn lru_map_evicts_oldest_and_refreshes_on_reinsert() {
        let mut lru = LruMap::new(3);
        lru.insert(1, "a");
        lru.insert(2, "b");
        lru.insert(3, "c");
        // Refresh 1
        lru.insert(1, "a2");
        // Insert 4 -> should evict 2 (oldest)
        lru.insert(4, "d");
        assert_eq!(lru.get(&2), None);
        assert_eq!(lru.get(&1), Some(&"a2"));
        assert_eq!(lru.get(&3), Some(&"c"));
        assert_eq!(lru.get(&4), Some(&"d"));
    }

    #[test]
    fn unchanged_publication_fast_path_and_keystone_wake() {
        let mut dir = RaidDirectorState::new();
        let mut entries = Vec::new();
        for i in 0..10 {
            let mut e = if i == 0 {
                meta(26.0, 32, "tank", false, "naked")
            } else if i <= 2 {
                meta(26.0, 42, "healer", true, "staff")
            } else {
                meta(26.0, 56, "damage", true, "bow")
            };
            e.id = 100 + i;
            entries.push(e);
        }
        dir.arm_failure_state("no_roster", 1000.0, &entries);
        assert_eq!(dir.pool_at_failure, Some(10));
        assert_eq!(dir.keystones_at_failure, Some((0, 2)));

        // Unchanged publication on member 103 should be handled without wake
        let (handled, woke) = dir.step_pool_publication_unchanged(
            103,
            10,
            26.0,
            56,
            true,
            "bow",
            0.0,
            2000.0,
            true,
        );
        assert!(handled);
        assert!(!woke);
        assert_eq!(dir.due, None);

        // Tank 100 equips armor -> becomes ready -> keystone wake!
        let woke_tank = dir.commit_pool_publication_meta(
            100,
            10,
            26.0,
            32,
            true,
            "plate",
            "tank",
            true,
            0.0,
            2000.0,
            true,
        );
        assert!(woke_tank);
        assert_eq!(dir.due.as_deref(), Some("raid_opportunity"));
    }

    #[test]
    fn anti_storm_cash_only_with_two_ready_tanks_does_not_wake() {
        let mut dir = RaidDirectorState::new();
        let mut entries = vec![
            ArmFailureEntry {
                id: 1,
                ..meta(26.0, 32, "tank", true, "plate")
            },
            ArmFailureEntry {
                id: 2,
                ..meta(26.0, 32, "tank", true, "plate")
            },
            ArmFailureEntry {
                id: 3,
                ..meta(26.0, 32, "tank", false, "plate")
            },
            ArmFailureEntry {
                id: 4,
                ..meta(26.0, 42, "healer", true, "staff")
            },
            ArmFailureEntry {
                id: 5,
                ..meta(26.0, 29, "healer", true, "staff")
            },
        ];
        entries[2].has_cash = false;
        for i in 10..20 {
            entries.push(ArmFailureEntry {
                id: i,
                ..meta(26.0, 56, "damage", true, "sword")
            });
        }
        dir.arm_failure_state("no_roster", 1000.0, &entries);
        assert_eq!(dir.keystones_at_failure, Some((2, 2)));

        // Tank 3 gets cash only (same gear_sig/level/class/role) with 2 ready tanks -> NO keystone wake
        let woke = dir.commit_pool_publication_meta(
            3,
            15,
            26.0,
            32,
            true,
            "plate",
            "tank",
            true,
            0.0,
            2000.0,
            true,
        );
        assert!(!woke);
        assert_eq!(dir.due, None);
    }

    #[test]
    fn forecast_cpu_budget_pacing_and_overrun_debt() {
        let mut dir = RaidDirectorState::new();
        dir.wake("start", true);
        let at = 1_800_000_000_000.0;
        assert!(dir.pre_pulse_check(at, true, 900_000.0, 0, 2));
        let gate = dir.pulse_admit_and_budget(at, false, true, true, 0.0, 0.5, true);
        assert!(gate.proceed);

        // Overrun 300ms forecast on 120ms/60s budget
        let out = dir.consume_forecast_budget(300.0, 0.5, 0.0, at);
        assert_eq!(out.available_ms, 0.0);
        assert_eq!(out.debt_ms, 180.0);
        assert_eq!(out.next_forecast_at, at + 150_000.0);
        assert!(out.cpu_exhausted);

        // At +60s, tokens = -60 (still in debt) -> cpu rest
        let gate2 = dir.pulse_admit_and_budget(at + 60_000.0, true, true, true, 0.0, 0.5, true);
        assert!(!gate2.proceed);
        assert!(gate2.deferred_search);
        assert_eq!(gate2.debt_ms, 60.0);
    }

    #[test]
    fn observe_progress_tracks_boss_minions_and_prep_buffs() {
        let mut dir = RaidDirectorState::new();
        let t0 = 1000.0;
        let p0 = dir.observe_progress(
            "p1",
            t0,
            10000.0,
            &[MinionSnap {
                id: 2,
                hp: 2000.0,
                max_hp: 2000.0,
            }],
            &[],
            false,
            t0,
        );
        assert_eq!(p0.progress_at, t0);

        // Guard took damage while boss regened
        let p1 = dir.observe_progress(
            "p1",
            t0,
            10000.0,
            &[MinionSnap {
                id: 2,
                hp: 1000.0,
                max_hp: 2000.0,
            }],
            &[],
            false,
            t0 + 420_000.0,
        );
        assert_eq!(p1.progress_at, t0 + 420_000.0);

        // Guard removed while hp > 0 -> counts as kill progress
        let p2 = dir.observe_progress("p1", t0, 10000.0, &[], &[], false, t0 + 600_000.0);
        assert_eq!(p2.progress_at, t0 + 600_000.0);

        // Once prepared, landed support casts no longer advance progress_at
        let p3 = dir.observe_progress(
            "p1",
            t0,
            10000.0,
            &[],
            &[t0 + 700_000.0],
            true,
            t0 + 700_000.0,
        );
        assert_eq!(p3.progress_at, t0 + 700_000.0);
        assert!(p3.prepared);
        let p4 = dir.observe_progress(
            "p1",
            t0,
            10000.0,
            &[],
            &[t0 + 800_000.0],
            false,
            t0 + 800_000.0,
        );
        assert_eq!(p4.progress_at, t0 + 700_000.0);
    }

    #[test]
    fn boss_choice_ranking_and_cursor_rotation_handles_nan() {
        let mut dir = RaidDirectorState::new();
        let items = vec![
            BossChoiceItem {
                index: 0,
                template_id: 100,
                avg_level: 30.0,
                score: f64::NAN,
            },
            BossChoiceItem {
                index: 1,
                template_id: 102,
                avg_level: 30.0,
                score: 10.0,
            },
            BossChoiceItem {
                index: 2,
                template_id: 101,
                avg_level: 30.0,
                score: 10.0,
            },
        ];
        let out = dir.rank_and_rotate_boss_choices("25:35", items.clone());
        assert_eq!(out.ordered_indices, vec![2, 1, 0]);
        dir.update_boss_cursor("25:35", out.offset, 1, out.ordered_indices.len());
        let out2 = dir.rank_and_rotate_boss_choices("25:35", items);
        assert_eq!(out2.ordered_indices, vec![1, 0, 2]);
    }

    #[test]
    fn room_available_matches_band_ceiling_rule() {
        // 2 bosses in 20s band, 1 alive, fraction 0.5 -> ceil(2*0.5) = 1; free-1 = 0 < 1 -> false
        assert!(!room_available(
            23.0,
            &[23.0, 24.0],
            &[10366, 10362],
            &[10366],
            &[],
            0.5
        ));
        // Both alive -> free-1 = 1 >= 1 -> true
        assert!(room_available(
            23.0,
            &[23.0, 24.0],
            &[10366, 10362],
            &[10366, 10362],
            &[],
            0.5
        ));
    }

    #[test]
    fn repair_surviving_and_sort_respect_caps_and_nan() {
        let members = vec![
            RepairMemberIn {
                id: 1,
                level: 30.0,
                role: "damage".to_string(),
                ready: true,
                cooldown_active: false,
                has_aggression: false,
                hydrated: true,
            },
            RepairMemberIn {
                id: 2,
                level: 28.0,
                role: "tank".to_string(),
                ready: true,
                cooldown_active: false,
                has_aggression: true,
                hydrated: false,
            },
            RepairMemberIn {
                id: 3,
                level: 40.0,
                role: "healer".to_string(),
                ready: true,
                cooldown_active: false,
                has_aggression: false,
                hydrated: true,
            },
        ];
        let out = filter_repair_surviving_base(&members, 1, false);
        assert!(!out.empty);
        // Anchor is tank (idx 1, lvl 28), idx 0 (lvl 30) fits within 7, idx 2 (lvl 40) dropped
        assert_eq!(out.base_indices, vec![1, 0]);
        assert_eq!(out.min_level, 28.0);
        assert_eq!(out.max_level, 30.0);

        let ranked = sort_repair_role_candidates(
            vec![
                RepairRankItem {
                    index: 0,
                    id: 10,
                    hydrated: false,
                    in_other_queue_tank: false,
                    score: f64::NAN,
                },
                RepairRankItem {
                    index: 1,
                    id: 11,
                    hydrated: true,
                    in_other_queue_tank: false,
                    score: 50.0,
                },
            ],
            false,
            true,
        );
        assert_eq!(ranked, vec![1, 0]);
    }

    #[test]
    fn hot_party_readiness_and_raid_capture_and_death_plan() {
        let members = vec![
            PartyMemberReadyIn {
                id: 1,
                phase: "cold".to_string(),
                has_account: true,
                activity: "dead".to_string(),
                wait_combat: false,
                wait_until: 0.0,
                travel: false,
                supply_errand: false,
                warehouse_workflow: false,
                hp: 0.0,
            },
            PartyMemberReadyIn {
                id: 2,
                phase: "cold".to_string(),
                has_account: true,
                activity: "grouped".to_string(),
                wait_combat: false,
                wait_until: 0.0,
                travel: false,
                supply_errand: false,
                warehouse_workflow: false,
                hp: 100.0,
            },
        ];
        assert_eq!(first_unready_party_member(&members, 1000.0, true), None);
        assert_eq!(
            first_unready_party_member(&members, 1000.0, false).as_deref(),
            Some("member_1_activity_dead")
        );

        let cap = capture_hot_raid_hp(&CaptureHotRaidHpIn {
            boss_template_id: 10131,
            party_id: "p1".to_string(),
            has_boss: false,
            boss_hp: 0.0,
            boss_max_hp: 0.0,
            boss_dead: true,
            boss_instance_id: None,
            prev_key: None,
            prev_max_hp: 0.0,
            prev_encounter_mob_max_hp: 0.0,
            prev_encounter_slices: 2.0,
            prev_raid_instance_id: None,
            prev_revision: 1.0,
            prev_winner_party_id: None,
            prev_defeated_at: None,
            hot_raid_boss_max_hp: 1000.0,
            hot_raid_boss_instance_id: Some("inst-1".to_string()),
            timestamp: 5000.0,
        });
        assert!(cap.defeated);
        assert_eq!(cap.max_hp, 1000.0);
        assert_eq!(cap.raid_instance_id.as_deref(), Some("inst-1"));
        assert_eq!(cap.winner_party_id.as_deref(), Some("p1"));
        assert_eq!(cap.revision, 2.0);

        let plan = raid_death_plan(400.0, 1000.0, None, "continue", "bard", true);
        assert!(plan.continued);
        assert_eq!(plan.remaining_hp_ratio, 0.4);
        assert_eq!(plan.casualty_role, "damage");
    }
}
