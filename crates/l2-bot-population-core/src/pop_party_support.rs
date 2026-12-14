//! Pure-safe Rust domain kernels for bot population party help, background job
//! registry scheduling/deadlines, cold raid encounter transactions, and global
//! bot chat budgeting.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};

use crate::{clamp, f64_cmp_asc, f64_cmp_desc, js_max};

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

#[inline]
fn finite_or(v: f64, fallback: f64) -> f64 {
    if v.is_finite() {
        v
    } else {
        fallback
    }
}

#[inline]
fn js_str_slice_120(s: &str) -> String {
    let mut units = Vec::with_capacity(120);
    for u in s.encode_utf16().take(120) {
        units.push(u);
    }
    String::from_utf16_lossy(&units)
}

// ============================================================================
// 1. ClanPartyHelp
// ============================================================================

pub const HELP_TTL_MS: f64 = 10.0 * 60_000.0;
pub const HELP_MAX_TRIES: u32 = 16;
pub const HELP_MAX_PENDING: usize = 64;

#[derive(Debug, Clone)]
pub struct HelpBotInput {
    pub character_id: f64,
    pub level: f64,
    pub phase: String,
    pub is_static_service: bool,
    pub activity: String,
    pub hp: f64,
    pub has_competition_wait: bool,
    pub has_pvp_encounter: bool,
    pub has_travel: bool,
    pub requires_party: bool,
    pub party_need_required: bool,
    pub has_clan_party_objective: bool,
    pub has_equipment_clan_goal: bool,
    pub has_party_request_clan_goal: bool,
    pub party_request_required: bool,
    pub has_party: bool,
}

pub fn is_help_available(bot: &HelpBotInput, grouped: bool, requesting_help: bool) -> bool {
    if bot.phase != "cold" || bot.is_static_service {
        return false;
    }
    let activity_ok = matches!(bot.activity.as_str(), "hunting" | "resting" | "party_wait")
        || (grouped && bot.activity == "grouped");
    if !activity_ok {
        return false;
    }
    if !(bot.hp > 0.0) {
        return false;
    }
    if bot.has_competition_wait || bot.has_pvp_encounter || bot.has_travel {
        return false;
    }
    if !requesting_help && (bot.requires_party || bot.party_need_required) {
        return false;
    }
    if bot.has_clan_party_objective
        || bot.has_equipment_clan_goal
        || bot.has_party_request_clan_goal
    {
        return false;
    }
    if !requesting_help && bot.party_request_required {
        return false;
    }
    grouped || !bot.has_party
}

pub fn rank_help_candidates(
    requester_id: f64,
    requester_level: f64,
    candidates: &[HelpBotInput],
) -> Vec<u32> {
    let req_key = f64_key(requester_id);
    let mut matched: Vec<(u32, f64)> = Vec::new();
    for (idx, cand) in candidates.iter().enumerate() {
        if f64_key(cand.character_id) != req_key && is_help_available(cand, false, false) {
            let diff = (cand.level - requester_level).abs();
            matched.push((idx as u32, diff));
        }
    }
    matched.sort_by(|a, b| f64_cmp_asc(a.1, b.1));
    matched.into_iter().map(|(idx, _)| idx).collect()
}

#[derive(Debug, Clone)]
pub struct HelpEntry {
    pub seq: u64,
    pub character_id: f64,
    pub clan_id: f64,
    pub expires_at: f64,
    pub due: bool,
    pub tries: u32,
    pub duty_key: Option<String>,
    pub duty_clan_id: Option<f64>,
    pub free: HashSet<u64>,
    pub ready: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HelpStoreCounts {
    pub pending_count: u32,
    pub duty_count: u32,
    pub any_due: bool,
    pub pending_clan_ids: Vec<f64>,
    pub requester_ids: Vec<f64>,
    pub free_ids: Vec<f64>,
    pub active_seqs: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HelpObserveOut {
    pub woke: bool,
    pub counts: HelpStoreCounts,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HelpDueEntry {
    pub seq: f64,
    pub character_id: f64,
    pub clan_id: f64,
    pub expires_at: f64,
    pub tries: u32,
    pub counts: HelpStoreCounts,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HelpCompleteOut {
    pub dropped_for_max_tries: bool,
    pub counts: HelpStoreCounts,
}

#[derive(Debug, Clone)]
pub struct HelpDutyEval {
    pub clan_id: f64,
    pub clan_goal_key: String,
    pub eligible: bool,
}

#[derive(Debug, Default)]
pub struct HelpStore {
    next_seq: u64,
    pending: Vec<HelpEntry>,
}

impl HelpStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn counts(&self) -> HelpStoreCounts {
        if self.pending.is_empty() {
            return HelpStoreCounts {
                pending_count: 0,
                duty_count: 0,
                any_due: false,
                pending_clan_ids: Vec::new(),
                requester_ids: Vec::new(),
                free_ids: Vec::new(),
                active_seqs: Vec::new(),
            };
        }
        let mut duty_count = 0u32;
        let mut any_due = false;
        let mut seen_clans = HashSet::new();
        let mut seen_free = HashSet::new();
        let mut pending_clan_ids = Vec::new();
        let mut requester_ids = Vec::with_capacity(self.pending.len());
        let mut free_ids = Vec::new();
        let mut active_seqs = Vec::with_capacity(self.pending.len());
        for entry in &self.pending {
            if entry.duty_key.is_some() {
                duty_count += 1;
            }
            if entry.due {
                any_due = true;
            }
            if seen_clans.insert(f64_key(entry.clan_id)) {
                pending_clan_ids.push(entry.clan_id);
            }
            requester_ids.push(entry.character_id);
            active_seqs.push(entry.seq as f64);
            for &fk in &entry.free {
                if seen_free.insert(fk) {
                    free_ids.push(f64::from_bits(fk));
                }
            }
        }
        HelpStoreCounts {
            pending_count: self.pending.len() as u32,
            duty_count,
            any_due,
            pending_clan_ids,
            requester_ids,
            free_ids,
            active_seqs,
        }
    }

    pub fn prune(&mut self, now: f64) {
        self.pending.retain(|entry| !(entry.expires_at <= now));
    }

    pub fn reset(&mut self) -> HelpStoreCounts {
        self.pending.clear();
        self.counts()
    }

    pub fn request(&mut self, character_id: f64, clan_id: f64, now: f64) -> (bool, HelpStoreCounts) {
        self.prune(now);
        let key = f64_key(character_id);
        if self.pending.iter().any(|e| f64_key(e.character_id) == key) {
            return (false, self.counts());
        }
        if self.pending.len() >= HELP_MAX_PENDING {
            return (false, self.counts());
        }
        self.next_seq += 1;
        self.pending.push(HelpEntry {
            seq: self.next_seq,
            character_id,
            clan_id,
            expires_at: now + HELP_TTL_MS,
            due: true,
            tries: 0,
            duty_key: None,
            duty_clan_id: None,
            free: HashSet::new(),
            ready: None,
        });
        (true, self.counts())
    }

    pub fn observe(
        &mut self,
        character_id: f64,
        clan_id: f64,
        now: f64,
        bot: Option<&HelpBotInput>,
        open_party: bool,
        raw_duty: Option<&HelpDutyEval>,
        duty_evals: &[HelpDutyEval],
    ) -> HelpObserveOut {
        if self.pending.is_empty() {
            return HelpObserveOut {
                woke: false,
                counts: self.counts(),
            };
        }
        let id_key = f64_key(character_id);
        let clan_key = f64_key(clan_id);
        let (avail_solo, avail_grouped, avail_req) = match bot {
            Some(b) => (
                is_help_available(b, false, false),
                is_help_available(b, true, false),
                is_help_available(b, false, true),
            ),
            None => (false, false, false),
        };
        let mut woke = false;
        let mut retained = Vec::with_capacity(self.pending.len());
        for mut entry in self.pending.drain(..) {
            if entry.expires_at <= now {
                continue;
            }
            if f64_key(entry.character_id) == id_key {
                let ready = if bot.is_some() {
                    if let Some(rd) = raw_duty.filter(|d| {
                        !d.clan_goal_key.is_empty() && f64_key(d.clan_id) == f64_key(entry.clan_id)
                    }) {
                        Some(format!("{}:{}", rd.clan_goal_key, rd.eligible))
                    } else {
                        Some(format!(":{}", avail_req))
                    }
                } else {
                    None
                };
                if ready != entry.ready
                    && ready.as_deref().is_some_and(|s| s.ends_with(":true"))
                    && !entry.due
                {
                    entry.due = true;
                    woke = true;
                }
                entry.ready = ready;
            } else {
                let is_free = if bot.is_none() || f64_key(entry.clan_id) != clan_key {
                    false
                } else if let (Some(dk), Some(dcid)) = (&entry.duty_key, entry.duty_clan_id) {
                    duty_evals
                        .iter()
                        .find(|d| d.clan_goal_key == *dk && f64_key(d.clan_id) == f64_key(dcid))
                        .is_some_and(|d| d.eligible)
                } else {
                    avail_solo || (avail_grouped && open_party)
                };
                if !is_free {
                    entry.free.remove(&id_key);
                } else if !entry.free.contains(&id_key) {
                    entry.free.insert(id_key);
                    if !entry.due
                        && entry.ready.as_deref().is_some_and(|s| s.ends_with(":true"))
                    {
                        entry.due = true;
                        woke = true;
                    }
                }
            }
            retained.push(entry);
        }
        self.pending = retained;
        HelpObserveOut {
            woke,
            counts: self.counts(),
        }
    }

    pub fn begin_process_one(
        &mut self,
        now: f64,
        listened_clan_ids: &[f64],
        clan_chat_enabled: bool,
    ) -> (Option<HelpDueEntry>, HelpStoreCounts) {
        self.prune(now);
        let listened: HashSet<u64> = listened_clan_ids.iter().map(|&c| f64_key(c)).collect();
        self.pending
            .retain(|entry| listened.contains(&f64_key(entry.clan_id)));
        if !clan_chat_enabled {
            self.pending.clear();
            return (None, self.counts());
        }
        let mut picked = None;
        for entry in &mut self.pending {
            if entry.due {
                entry.due = false;
                picked = Some((
                    entry.seq,
                    entry.character_id,
                    entry.clan_id,
                    entry.expires_at,
                    entry.tries,
                ));
                break;
            }
        }
        let counts = self.counts();
        let due_entry = picked.map(|(seq, character_id, clan_id, expires_at, tries)| HelpDueEntry {
            seq: seq as f64,
            character_id,
            clan_id,
            expires_at,
            tries,
            counts: counts.clone(),
        });
        (due_entry, counts)
    }

    pub fn drop_entry(&mut self, seq: f64) -> HelpStoreCounts {
        let target = seq as u64;
        self.pending.retain(|e| e.seq != target);
        self.counts()
    }

    pub fn set_plea_context(
        &mut self,
        seq: f64,
        duty_key: Option<String>,
        duty_clan_id: Option<f64>,
        free_ids: &[f64],
        ready: Option<String>,
    ) -> HelpStoreCounts {
        let target = seq as u64;
        if let Some(entry) = self.pending.iter_mut().find(|e| e.seq == target) {
            entry.duty_key = duty_key.filter(|k| !k.is_empty());
            entry.duty_clan_id = if entry.duty_key.is_some() {
                duty_clan_id
            } else {
                None
            };
            entry.free.clear();
            for &id in free_ids {
                entry.free.insert(f64_key(id));
            }
            entry.ready = ready;
        }
        self.counts()
    }

    pub fn complete_plea(&mut self, seq: f64, helped: bool) -> HelpCompleteOut {
        let target = seq as u64;
        if helped {
            self.pending.retain(|e| e.seq != target);
            return HelpCompleteOut {
                dropped_for_max_tries: false,
                counts: self.counts(),
            };
        }
        let mut dropped = false;
        if let Some(idx) = self.pending.iter().position(|e| e.seq == target) {
            self.pending[idx].tries += 1;
            if self.pending[idx].tries >= HELP_MAX_TRIES {
                self.pending.remove(idx);
                dropped = true;
            }
        }
        HelpCompleteOut {
            dropped_for_max_tries: dropped,
            counts: self.counts(),
        }
    }
}

// ============================================================================
// 2. BackgroundJobRegistry
// ============================================================================

#[derive(Debug, Clone, Eq, PartialEq)]
struct DeadlineHeapItem {
    due_at_bits: i64,
    token_id: u64,
}

impl Ord for DeadlineHeapItem {
    fn cmp(&self, other: &Self) -> Ordering {
        // Reverse order for min-heap: smallest due_at_bits, then smallest token_id.
        other
            .due_at_bits
            .cmp(&self.due_at_bits)
            .then_with(|| other.token_id.cmp(&self.token_id))
    }
}

impl PartialOrd for DeadlineHeapItem {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Debug, Clone)]
pub struct JobRecord {
    pub name: String,
    pub interval_ms: f64,
    pub offset_ms: f64,
    pub next_due_at: f64,
    pub in_flight: bool,
    pub due: f64,
    pub started: f64,
    pub completed: f64,
    pub skipped: f64,
    pub deferred: f64,
    pub coalesced: f64,
    pub errors: f64,
    pub last_started_at: f64,
    pub last_completed_at: f64,
}

#[derive(Debug, Clone, Default)]
pub struct RegistryMetrics {
    pub ticks: f64,
    pub due: f64,
    pub started: f64,
    pub completed: f64,
    pub skipped: f64,
    pub deferred: f64,
    pub coalesced: f64,
    pub errors: f64,
}

#[derive(Debug, Clone)]
pub struct RegistrySnapshot {
    pub running: bool,
    pub started_at: f64,
    pub tick_ms: f64,
    pub registered: u32,
    pub in_flight: u32,
    pub metrics: RegistryMetrics,
    pub jobs: Vec<JobRecord>,
}

#[derive(Debug)]
pub struct JobRegistryCore {
    pub tick_ms: f64,
    pub started: bool,
    pub started_at: f64,
    jobs: Vec<JobRecord>,
    job_index: HashMap<String, usize>,
    next_token_id: u64,
    live_tokens: HashSet<u64>,
    deadline_heap: BinaryHeap<DeadlineHeapItem>,
    pub metrics: RegistryMetrics,
}

impl JobRegistryCore {
    pub fn new(tick_ms: f64) -> Self {
        let tick = finite_or(tick_ms, 250.0).floor().max(50.0);
        Self {
            tick_ms: tick,
            started: false,
            started_at: 0.0,
            jobs: Vec::new(),
            job_index: HashMap::new(),
            next_token_id: 0,
            live_tokens: HashSet::new(),
            deadline_heap: BinaryHeap::new(),
            metrics: RegistryMetrics::default(),
        }
    }

    pub fn register(
        &mut self,
        name: &str,
        interval_ms: f64,
        offset_ms: f64,
    ) -> Result<(), String> {
        if self.started {
            return Err("background job registry is already started".to_string());
        }
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err("background job name is required".to_string());
        }
        if self.job_index.contains_key(trimmed) {
            return Err(format!("background job already registered: {trimmed}"));
        }
        let interval = finite_or(interval_ms, self.tick_ms)
            .floor()
            .max(self.tick_ms);
        let offset = finite_or(offset_ms, 0.0).floor().max(0.0);
        let idx = self.jobs.len();
        self.job_index.insert(trimmed.to_string(), idx);
        self.jobs.push(JobRecord {
            name: trimmed.to_string(),
            interval_ms: interval,
            offset_ms: offset,
            next_due_at: 0.0,
            in_flight: false,
            due: 0.0,
            started: 0.0,
            completed: 0.0,
            skipped: 0.0,
            deferred: 0.0,
            coalesced: 0.0,
            errors: 0.0,
            last_started_at: 0.0,
            last_completed_at: 0.0,
        });
        Ok(())
    }

    pub fn start(&mut self, started_at: f64) -> bool {
        if self.started {
            return false;
        }
        self.started = true;
        self.started_at = finite_or(started_at, 0.0).floor();
        for job in &mut self.jobs {
            job.next_due_at = self.started_at + job.offset_ms;
        }
        true
    }

    pub fn stop(&mut self) {
        self.started = false;
        self.live_tokens.clear();
        self.deadline_heap.clear();
    }

    pub fn arm_deadline(&mut self, due_at: f64) -> f64 {
        self.next_token_id += 1;
        let token_id = self.next_token_id;
        self.live_tokens.insert(token_id);
        self.deadline_heap.push(DeadlineHeapItem {
            due_at_bits: due_at as i64,
            token_id,
        });
        // Compact stale entries if heap grows well beyond active tokens.
        if self.deadline_heap.len() > self.live_tokens.len() * 4 + 64 {
            let active = &self.live_tokens;
            let kept: Vec<DeadlineHeapItem> = self
                .deadline_heap
                .drain()
                .filter(|item| active.contains(&item.token_id))
                .collect();
            self.deadline_heap = BinaryHeap::from(kept);
        }
        token_id as f64
    }

    pub fn cancel_deadline(&mut self, token_id: f64) -> bool {
        if !token_id.is_finite() || token_id <= 0.0 || token_id.fract() != 0.0 {
            return false;
        }
        self.live_tokens.remove(&(token_id as u64))
    }

    fn peek_active_deadline_due(&mut self) -> Option<i64> {
        while let Some(top) = self.deadline_heap.peek() {
            if self.live_tokens.contains(&top.token_id) {
                return Some(top.due_at_bits);
            }
            self.deadline_heap.pop();
        }
        None
    }

    pub fn begin_tick(&mut self, now: f64, diagnostics: bool) -> Option<bool> {
        if !self.started {
            return None;
        }
        let now_floor = now.floor();
        if diagnostics {
            self.metrics.ticks += 1.0;
        }
        let has_due_deadline = self
            .peek_active_deadline_due()
            .is_some_and(|due| (due as f64) <= now_floor);
        Some(has_due_deadline)
    }

    pub fn pop_due_deadline(&mut self, now: f64) -> Option<f64> {
        let now_floor = now.floor();
        while let Some(top) = self.deadline_heap.peek() {
            if !self.live_tokens.contains(&top.token_id) {
                self.deadline_heap.pop();
                continue;
            }
            if (top.due_at_bits as f64) > now_floor {
                return None;
            }
            let item = self.deadline_heap.pop()?;
            self.live_tokens.remove(&item.token_id);
            return Some(item.token_id as f64);
        }
        None
    }

    pub fn collect_due_jobs(&mut self, now: f64, diagnostics: bool) -> Vec<String> {
        let now_floor = now.floor();
        let mut due_names = Vec::new();
        for job in &mut self.jobs {
            if now_floor < job.next_due_at {
                continue;
            }
            let due_count = ((now_floor - job.next_due_at) / job.interval_ms).floor() + 1.0;
            job.next_due_at += due_count * job.interval_ms;
            if diagnostics {
                job.due += due_count;
                self.metrics.due += due_count;
            }
            if job.in_flight {
                if diagnostics {
                    job.deferred += due_count;
                    self.metrics.deferred += due_count;
                }
                continue;
            }
            if due_count > 1.0 && diagnostics {
                let coalesced = due_count - 1.0;
                job.coalesced += coalesced;
                self.metrics.coalesced += coalesced;
            }
            job.in_flight = true;
            if diagnostics {
                job.started += 1.0;
                job.last_started_at = now_floor;
                self.metrics.started += 1.0;
            }
            due_names.push(job.name.clone());
        }
        due_names
    }

    /// `outcome`: 0 = stopped_before_start, 1 = completed, 2 = error.
    pub fn finish_job(
        &mut self,
        name: &str,
        outcome: u8,
        skipped: bool,
        now: f64,
        diagnostics: bool,
    ) {
        let Some(&idx) = self.job_index.get(name) else {
            return;
        };
        let job = &mut self.jobs[idx];
        match outcome {
            1 => {
                if diagnostics {
                    job.completed += 1.0;
                    self.metrics.completed += 1.0;
                    if skipped {
                        job.skipped += 1.0;
                        self.metrics.skipped += 1.0;
                    }
                }
            }
            2 => {
                if diagnostics {
                    job.errors += 1.0;
                    self.metrics.errors += 1.0;
                }
            }
            _ => {}
        }
        job.in_flight = false;
        if diagnostics {
            job.last_completed_at = now;
        }
    }

    pub fn record_error(&mut self, diagnostics: bool) {
        if diagnostics {
            self.metrics.errors += 1.0;
        }
    }

    pub fn snapshot(&self) -> RegistrySnapshot {
        let in_flight = self.jobs.iter().filter(|j| j.in_flight).count() as u32;
        RegistrySnapshot {
            running: self.started,
            started_at: self.started_at,
            tick_ms: self.tick_ms,
            registered: self.jobs.len() as u32,
            in_flight,
            metrics: self.metrics.clone(),
            jobs: self.jobs.clone(),
        }
    }
}

// ============================================================================
// 3. ColdRaidEncounter
// ============================================================================

pub const RAID_PARTICIPANT_LEASE_MS: f64 = 120_000.0;

pub fn raid_key_for(spot_boss_template_id: f64, target_npc_id: f64) -> Option<String> {
    let raw = if spot_boss_template_id != 0.0 && !spot_boss_template_id.is_nan() {
        spot_boss_template_id
    } else {
        target_npc_id
    };
    let id = finite_or(raw, 0.0);
    if id > 0.0 {
        Some(format!("raid:{id}"))
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RaidParticipant {
    pub party_id: String,
    pub at: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RaidRecord {
    pub version: u32,
    pub key: String,
    pub boss_template_id: f64,
    pub raid_instance_id: Option<String>,
    pub status: String,
    pub hp: Option<f64>,
    pub has_max_hp: bool,
    pub max_hp: Option<f64>,
    pub participants: Option<Vec<RaidParticipant>>,
    pub combat_participant_ids: Option<Vec<f64>>,
    pub revision: f64,
    pub updated_at: f64,
    pub winner_party_id: Option<String>,
    pub defeated_at: Option<f64>,
    pub external_engaged: bool,
    pub reset_at: Option<f64>,
    pub remaining_hp_ratio: Option<f64>,
    pub failure_reason: Option<String>,
    pub failed_at: Option<f64>,
    pub has_failed_party_id: bool,
    pub failed_party_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RaidBeginInput {
    pub boss_template_id: f64,
    pub target_npc_id: f64,
    pub instance_id: Option<String>,
    pub world_unavailable: bool,
    pub external_engaged: bool,
    pub timestamp: f64,
    pub authoritative: Option<RaidRecord>,
    pub party_snapshot: Option<RaidRecord>,
}

#[derive(Debug, Clone)]
pub struct RaidBeginOut {
    pub record: RaidRecord,
    /// 0 = unchanged/fresh, 1 = adopted authoritative, 2 = adopted party_snapshot, 3 = cleared
    pub payload_action: u8,
}

#[derive(Debug, Clone)]
pub struct RaidRecordOut {
    pub record: RaidRecord,
    /// true when active encounter payload should be updated from fight.encounter (or cleared if won)
    pub mutates_payload: bool,
    pub clear_payload: bool,
}

#[derive(Debug, Clone)]
pub struct RaidFailOut {
    pub failed: RaidRecord,
    pub clear_stored_payload: bool,
}

#[derive(Debug, Clone)]
struct RaidTransaction {
    id: String,
    member_ids: Vec<f64>,
    acknowledgements: HashMap<u64, bool>,
}

#[derive(Debug, Default)]
pub struct RaidEncounterStore {
    encounters: HashMap<String, RaidRecord>,
    drafts: HashMap<String, HashMap<String, RaidRecord>>,
    pending: HashMap<String, RaidTransaction>,
}

impl RaidEncounterStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.encounters.clear();
        self.drafts.clear();
        self.pending.clear();
    }

    fn map_mut(&mut self, draft_id: Option<&str>) -> &mut HashMap<String, RaidRecord> {
        match draft_id {
            Some(id) => self.drafts.entry(id.to_string()).or_default(),
            None => &mut self.encounters,
        }
    }

    fn map_get(&self, draft_id: Option<&str>, key: &str) -> Option<&RaidRecord> {
        match draft_id {
            Some(id) => self.drafts.get(id).and_then(|m| m.get(key)),
            None => self.encounters.get(key),
        }
    }

    pub fn begin(&mut self, draft_id: Option<&str>, input: &RaidBeginInput) -> Option<RaidBeginOut> {
        let key = raid_key_for(input.boss_template_id, input.target_npc_id)?;
        let instance_id = input.instance_id.as_ref().filter(|s| !s.is_empty()).cloned();

        let matches_candidate = |rec: &RaidRecord| -> bool {
            rec.key == key
                && (instance_id.is_none() || rec.raid_instance_id == instance_id)
        };

        let mut candidates: Vec<(u8, &RaidRecord)> = Vec::new();
        if let Some(auth) = input.authoritative.as_ref().filter(|r| matches_candidate(r)) {
            candidates.push((1, auth));
        }
        if let Some(snap) = input.party_snapshot.as_ref().filter(|r| {
            r.version == 1 && r.status != "failed" && matches_candidate(r)
        }) {
            candidates.push((2, snap));
        }
        candidates.sort_by(|a, b| {
            f64_cmp_desc(finite_or(a.1.updated_at, 0.0), finite_or(b.1.updated_at, 0.0))
        });

        let persisted = candidates
            .iter()
            .find(|(_, r)| r.status == "defeated")
            .or_else(|| candidates.first())
            .copied();

        let mut payload_action = 0u8;
        if let Some(ref inst) = instance_id {
            let mismatch = self
                .map_get(draft_id, &key)
                .is_some_and(|c| c.raid_instance_id.as_deref() != Some(inst.as_str()));
            if mismatch {
                self.map_mut(draft_id).remove(&key);
                payload_action = 3;
            }
        }

        let current = self.map_get(draft_id, &key).cloned();
        let should_adopt = match (&current, persisted) {
            (None, _) => true,
            (Some(curr), Some((_, p))) => {
                (p.status == "defeated" && curr.status != "defeated" && curr.hp.is_none())
                    || finite_or(p.updated_at, 0.0) > finite_or(curr.updated_at, 0.0)
            }
            (Some(_), None) => false,
        };

        if should_adopt {
            if let Some((src_tag, p)) = persisted {
                self.map_mut(draft_id).insert(key.clone(), p.clone());
                payload_action = src_tag;
            }
        }

        let boss_id = finite_or(
            if input.boss_template_id != 0.0 && !input.boss_template_id.is_nan() {
                input.boss_template_id
            } else {
                input.target_npc_id
            },
            0.0,
        );

        let mut record = self.map_get(draft_id, &key).cloned().unwrap_or_else(|| {
            payload_action = 3;
            RaidRecord {
                version: 1,
                key: key.clone(),
                boss_template_id: boss_id,
                raid_instance_id: instance_id.clone(),
                status: if input.world_unavailable {
                    "unavailable".to_string()
                } else {
                    "active".to_string()
                },
                hp: None,
                has_max_hp: false,
                max_hp: None,
                participants: None,
                combat_participant_ids: None,
                revision: 0.0,
                updated_at: input.timestamp,
                winner_party_id: None,
                defeated_at: None,
                external_engaged: false,
                reset_at: None,
                remaining_hp_ratio: None,
                failure_reason: None,
                failed_at: None,
                has_failed_party_id: false,
                failed_party_id: None,
            }
        });
        record.external_engaged = input.external_engaged;
        self.map_mut(draft_id).insert(key, record.clone());
        Some(RaidBeginOut {
            record,
            payload_action,
        })
    }

    pub fn record(
        &mut self,
        draft_id: Option<&str>,
        party_id: &str,
        shared: &RaidRecord,
        won: bool,
        encounter_hp: f64,
        encounter_max_hp: f64,
        debug_remaining_hp: f64,
        timestamp: f64,
        participant_ids: &[f64],
    ) -> Option<RaidRecordOut> {
        if shared.key.is_empty() {
            return None;
        }
        let current = self
            .map_get(draft_id, &shared.key)
            .cloned()
            .unwrap_or_else(|| shared.clone());
        if current.raid_instance_id != shared.raid_instance_id || current.status == "defeated" {
            return Some(RaidRecordOut {
                record: current,
                mutates_payload: false,
                clear_payload: false,
            });
        }

        let next_hp = if won {
            Some(0.0)
        } else if encounter_hp.is_finite() {
            Some(encounter_hp)
        } else if debug_remaining_hp.is_finite() {
            Some(debug_remaining_hp)
        } else {
            current.hp.filter(|v| v.is_finite())
        };

        let cur_max_hp = finite_or(current.max_hp.unwrap_or(0.0), 0.0);
        let max_hp_val = finite_or(encounter_max_hp, cur_max_hp);
        let max_hp = if max_hp_val != 0.0 && !max_hp_val.is_nan() {
            Some(max_hp_val)
        } else {
            None
        };

        let mut participants = current.participants.unwrap_or_default();
        if let Some(existing) = participants.iter_mut().find(|p| p.party_id == party_id) {
            existing.at = timestamp;
        } else {
            participants.push(RaidParticipant {
                party_id: party_id.to_string(),
                at: timestamp,
            });
        }

        let mut seen_ids = HashSet::new();
        let mut combat_ids = Vec::new();
        for &id in current
            .combat_participant_ids
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .chain(participant_ids.iter())
        {
            if seen_ids.insert(f64_key(id)) {
                combat_ids.push(id);
            }
        }

        let next = RaidRecord {
            version: 1,
            key: current.key.clone(),
            boss_template_id: current.boss_template_id,
            raid_instance_id: current.raid_instance_id,
            status: if won {
                "defeated".to_string()
            } else {
                "active".to_string()
            },
            hp: next_hp,
            has_max_hp: true,
            max_hp,
            participants: Some(participants),
            combat_participant_ids: Some(combat_ids),
            revision: finite_or(current.revision, 0.0) + 1.0,
            updated_at: timestamp,
            winner_party_id: if won {
                Some(party_id.to_string())
            } else {
                current.winner_party_id
            },
            defeated_at: if won {
                Some(timestamp)
            } else {
                current.defeated_at
            },
            external_engaged: current.external_engaged,
            reset_at: current.reset_at,
            remaining_hp_ratio: current.remaining_hp_ratio,
            failure_reason: current.failure_reason,
            failed_at: current.failed_at,
            has_failed_party_id: current.has_failed_party_id,
            failed_party_id: current.failed_party_id,
        };
        self.map_mut(draft_id)
            .insert(shared.key.clone(), next.clone());
        Some(RaidRecordOut {
            record: next,
            mutates_payload: true,
            clear_payload: won,
        })
    }

    pub fn fail(
        &mut self,
        draft_id: Option<&str>,
        party_id: Option<&str>,
        shared: &RaidRecord,
        encounter_mob_max_hp: f64,
        timestamp: f64,
        reason: &str,
    ) -> Option<RaidFailOut> {
        if shared.key.is_empty() {
            return None;
        }
        let current = self
            .map_get(draft_id, &shared.key)
            .cloned()
            .unwrap_or_else(|| shared.clone());
        if current.raid_instance_id != shared.raid_instance_id || current.status == "defeated" {
            return Some(RaidFailOut {
                failed: current,
                clear_stored_payload: false,
            });
        }

        let hp = finite_or(current.hp.unwrap_or(0.0), 0.0).max(0.0);
        let raw_max_hp = match current.max_hp {
            Some(m) if m != 0.0 && !m.is_nan() => m,
            _ => encounter_mob_max_hp,
        };
        let hp_fallback = if hp != 0.0 && !hp.is_nan() { hp } else { 1.0 };
        let max_hp = finite_or(raw_max_hp, hp_fallback).max(1.0);
        let revision = finite_or(current.revision, 0.0) + 1.0;

        let failed = RaidRecord {
            status: "failed".to_string(),
            hp: Some(hp),
            has_max_hp: true,
            max_hp: Some(max_hp),
            remaining_hp_ratio: Some(clamp(hp / max_hp, 0.0, 1.0)),
            failure_reason: Some(reason.to_string()),
            failed_at: Some(timestamp),
            has_failed_party_id: true,
            failed_party_id: party_id.filter(|s| !s.is_empty()).map(str::to_string),
            revision,
            updated_at: timestamp,
            ..current.clone()
        };

        let participants: Vec<RaidParticipant> = current
            .participants
            .unwrap_or_default()
            .into_iter()
            .filter(|p| {
                Some(p.party_id.as_str()) != party_id
                    && timestamp - finite_or(p.at, 0.0) < RAID_PARTICIPANT_LEASE_MS
            })
            .collect();
        let contested = !participants.is_empty() || current.external_engaged;

        let stored = RaidRecord {
            status: "active".to_string(),
            hp: Some(if contested { hp } else { max_hp }),
            has_max_hp: true,
            max_hp: Some(max_hp),
            participants: Some(participants),
            combat_participant_ids: if contested {
                current.combat_participant_ids
            } else {
                Some(Vec::new())
            },
            revision,
            updated_at: timestamp,
            winner_party_id: None,
            defeated_at: None,
            reset_at: if contested {
                current.reset_at
            } else {
                Some(timestamp)
            },
            ..current
        };
        self.map_mut(draft_id).insert(shared.key.clone(), stored);
        Some(RaidFailOut {
            failed,
            clear_stored_payload: !contested,
        })
    }

    pub fn stage_begin(&mut self, key: &str, id: &str, member_ids: &[f64]) -> Result<bool, String> {
        if self.pending.contains_key(key) {
            return Err("raid_step_pending".to_string());
        }
        let mut draft = HashMap::new();
        let has_existing = if let Some(existing) = self.encounters.get(key) {
            draft.insert(key.to_string(), existing.clone());
            true
        } else {
            false
        };
        self.drafts.insert(id.to_string(), draft);
        self.pending.insert(
            key.to_string(),
            RaidTransaction {
                id: id.to_string(),
                member_ids: member_ids.to_vec(),
                acknowledgements: HashMap::new(),
            },
        );
        Ok(has_existing)
    }

    pub fn stage_snapshot(&self, id: &str, key: &str) -> Option<RaidRecord> {
        self.drafts.get(id).and_then(|d| d.get(key)).cloned()
    }

    pub fn abort(&mut self, id: &str) -> Option<String> {
        let key = self
            .pending
            .iter()
            .find(|(_, tx)| tx.id == id)
            .map(|(k, _)| k.clone());
        if let Some(ref k) = key {
            self.pending.remove(k);
        }
        self.drafts.remove(id);
        key
    }

    /// Returns `Some((key, committed))` when all members acknowledged and transaction closed.
    pub fn acknowledge(&mut self, id: &str, character_id: f64, ok: bool) -> Option<(String, bool)> {
        let key = self
            .pending
            .iter()
            .find(|(_, tx)| tx.id == id)
            .map(|(k, _)| k.clone())?;
        let char_key = f64_key(character_id);
        let ready_to_close = {
            let tx = self.pending.get_mut(&key)?;
            if !tx.member_ids.iter().any(|&m| f64_key(m) == char_key) {
                return None;
            }
            tx.acknowledgements.insert(char_key, ok);
            tx.member_ids
                .iter()
                .all(|&m| tx.acknowledgements.contains_key(&f64_key(m)))
        };
        if !ready_to_close {
            return None;
        }
        let all_ok = self
            .pending
            .get(&key)
            .is_some_and(|tx| tx.acknowledgements.values().all(|&v| v));
        let mut committed = false;
        if all_ok {
            if let Some(rec) = self.drafts.get(id).and_then(|d| d.get(&key)).cloned() {
                self.encounters.insert(key.clone(), rec);
                committed = true;
            }
        }
        self.abort(id);
        Some((key, committed))
    }
}

// ============================================================================
// 4. BotGlobalChat
// ============================================================================

pub const CHAT_TOPIC_INTERVAL_MS: f64 = 15.0 * 60_000.0;
pub const CHAT_SPEAKER_INTERVAL_MS: f64 = 10.0 * 60_000.0;
pub const CHAT_MAX_RECENT: usize = 128;

#[derive(Debug, Clone)]
struct RecentChatEntry {
    id_key: u64,
    topic: String,
    at: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChatSendCheck {
    pub ok: bool,
    pub last_text: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChatCommitOut {
    pub text: String,
    pub next_global_at: f64,
}

#[derive(Debug, Default)]
pub struct GlobalChatStore {
    last_global_at: Option<f64>,
    next_global_at: f64,
    recent: VecDeque<RecentChatEntry>,
    last_text_by_topic: HashMap<String, String>,
}

impl GlobalChatStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.last_global_at = None;
        self.next_global_at = 0.0;
        self.recent.clear();
        self.last_text_by_topic.clear();
    }

    fn prune_recent(&mut self, now: f64) {
        while let Some(front) = self.recent.front() {
            if now - front.at >= CHAT_TOPIC_INTERVAL_MS {
                self.recent.pop_front();
            } else {
                break;
            }
        }
    }

    pub fn available(
        &mut self,
        id: f64,
        topic: &str,
        now: f64,
        reaction_global_open: bool,
        budget_can_reply: bool,
        topic_interval_ms: f64,
    ) -> bool {
        self.prune_recent(now);
        if self.last_global_at.is_some() && now < self.next_global_at {
            return false;
        }
        if reaction_global_open || !budget_can_reply {
            return false;
        }
        let interval = if topic == "death" {
            CHAT_TOPIC_INTERVAL_MS
        } else {
            topic_interval_ms
        };
        let id_key = f64_key(id);
        !self.recent.iter().any(|entry| {
            (entry.topic == topic && now - entry.at < interval)
                || (entry.id_key == id_key && now - entry.at < CHAT_SPEAKER_INTERVAL_MS)
        })
    }

    pub fn filter_ambient_topics(
        &mut self,
        id: f64,
        topics: &[String],
        now: f64,
        reaction_global_open: bool,
        budget_can_reply: bool,
        topic_interval_ms: f64,
    ) -> Vec<String> {
        if !self.available(
            id,
            "",
            now,
            reaction_global_open,
            budget_can_reply,
            topic_interval_ms,
        ) {
            return Vec::new();
        }
        let id_key = f64_key(id);
        topics
            .iter()
            .filter(|topic| {
                let interval = if topic.as_str() == "death" {
                    CHAT_TOPIC_INTERVAL_MS
                } else {
                    topic_interval_ms
                };
                !self.recent.iter().any(|entry| {
                    (entry.topic == **topic && now - entry.at < interval)
                        || (entry.id_key == id_key && now - entry.at < CHAT_SPEAKER_INTERVAL_MS)
                })
            })
            .cloned()
            .collect()
    }

    pub fn speaker_available(&self, id: f64, now: f64, budget_can_reply: bool) -> bool {
        if !budget_can_reply {
            return false;
        }
        let id_key = f64_key(id);
        !self
            .recent
            .iter()
            .any(|entry| entry.id_key == id_key && now - entry.at < CHAT_SPEAKER_INTERVAL_MS)
    }

    pub fn record_reply(&mut self, id: f64, topic: &str, now: f64, min_interval_ms: f64) -> f64 {
        self.next_global_at = js_max(now, self.next_global_at) + min_interval_ms;
        self.recent.push_back(RecentChatEntry {
            id_key: f64_key(id),
            topic: format!("reply:{topic}"),
            at: now,
        });
        if self.recent.len() > CHAT_MAX_RECENT {
            self.recent.pop_front();
        }
        self.next_global_at
    }

    pub fn begin_send(
        &mut self,
        id: f64,
        topic: &str,
        now: f64,
        reaction_global_open: bool,
        budget_can_reply: bool,
        topic_interval_ms: f64,
    ) -> ChatSendCheck {
        let ok = self.available(
            id,
            topic,
            now,
            reaction_global_open,
            budget_can_reply,
            topic_interval_ms,
        );
        let last_text = if ok {
            self.last_text_by_topic.get(topic).cloned()
        } else {
            None
        };
        ChatSendCheck { ok, last_text }
    }

    pub fn commit_send(
        &mut self,
        id: f64,
        topic: &str,
        templates: &[String],
        voice_line: Option<&str>,
        now: f64,
        min_interval_ms: f64,
        rand_pick: f64,
        rand_jitter: f64,
    ) -> ChatCommitOut {
        let text = match voice_line.filter(|s| !s.is_empty()) {
            Some(line) => line.to_string(),
            None => {
                let last = self.last_text_by_topic.get(topic).map(String::as_str);
                let fresh: Vec<&String> = templates
                    .iter()
                    .filter(|t| Some(t.as_str()) != last)
                    .collect();
                if !fresh.is_empty() {
                    let idx = ((rand_pick * fresh.len() as f64).floor() as usize).min(fresh.len() - 1);
                    js_str_slice_120(fresh[idx])
                } else if !templates.is_empty() {
                    let idx = ((rand_pick * templates.len() as f64).floor() as usize)
                        .min(templates.len() - 1);
                    js_str_slice_120(&templates[idx])
                } else {
                    String::new()
                }
            }
        };
        self.last_text_by_topic
            .insert(topic.to_string(), text.clone());
        self.last_global_at = Some(now);
        self.next_global_at = now + min_interval_ms * (1.0 + rand_jitter * 0.75);
        self.recent.push_back(RecentChatEntry {
            id_key: f64_key(id),
            topic: topic.to_string(),
            at: now,
        });
        if self.recent.len() > CHAT_MAX_RECENT {
            self.recent.pop_front();
        }
        ChatCommitOut {
            text,
            next_global_at: self.next_global_at,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_bot(id: f64, level: f64) -> HelpBotInput {
        HelpBotInput {
            character_id: id,
            level,
            phase: "cold".to_string(),
            is_static_service: false,
            activity: "hunting".to_string(),
            hp: 500.0,
            has_competition_wait: false,
            has_pvp_encounter: false,
            has_travel: false,
            requires_party: false,
            party_need_required: false,
            has_clan_party_objective: false,
            has_equipment_clan_goal: false,
            has_party_request_clan_goal: false,
            party_request_required: false,
            has_party: false,
        }
    }

    #[test]
    fn help_store_request_observe_and_max_tries() {
        let mut store = HelpStore::new();
        let (ok, counts) = store.request(1.0, 11.0, 1000.0);
        assert!(ok);
        assert_eq!(counts.pending_count, 1);
        assert!(counts.any_due);
        // Duplicate requester is rejected.
        assert!(!store.request(1.0, 11.0, 1000.0).0);

        let (due, _) = store.begin_process_one(1000.0, &[11.0], true);
        let due = due.expect("due plea");
        assert_eq!(due.character_id, 1.0);

        let req_bot = sample_bot(1.0, 20.0);
        let helper_bot = sample_bot(2.0, 20.0);
        store.set_plea_context(
            due.seq,
            None,
            None,
            &[2.0],
            Some(":true".to_string()),
        );
        let out = store.complete_plea(due.seq, false);
        assert!(!out.dropped_for_max_tries);

        // Already free helper re-observed wakes nothing.
        let obs = store.observe(2.0, 11.0, 1000.0, Some(&helper_bot), false, None, &[]);
        assert!(!obs.woke);

        // Helper leaves cache, then returns free -> wakes plea.
        assert!(!store.observe(2.0, 11.0, 1000.0, None, false, None, &[]).woke);
        assert!(store
            .observe(2.0, 11.0, 1000.0, Some(&helper_bot), false, None, &[])
            .woke);

        // Max tries drops the plea.
        for _ in 1..HELP_MAX_TRIES {
            let (next_due, _) = store.begin_process_one(1000.0, &[11.0], true);
            let seq = next_due.unwrap().seq;
            let done = store.complete_plea(seq, false);
            if done.dropped_for_max_tries {
                assert_eq!(done.counts.pending_count, 0);
                return;
            }
            store.observe(2.0, 11.0, 1000.0, None, false, None, &[]);
            store.observe(2.0, 11.0, 1000.0, Some(&helper_bot), false, None, &[]);
            let _ = &req_bot;
        }
        panic!("expected plea to drop at MAX_TRIES");
    }

    #[test]
    fn help_rank_candidates_handles_nan_safely() {
        let mut c1 = sample_bot(2.0, 25.0);
        let mut c2 = sample_bot(3.0, f64::NAN);
        let c3 = sample_bot(4.0, 21.0);
        c1.level = 25.0;
        c2.level = f64::NAN;
        let ranked = rank_help_candidates(1.0, 20.0, &[c1, c2, c3]);
        assert_eq!(ranked, vec![2, 0, 1]);
    }

    #[test]
    fn job_registry_deadlines_and_stop_fence() {
        let mut reg = JobRegistryCore::new(250.0);
        reg.register("a", 1000.0, 0.0).unwrap();
        reg.register("b", 1000.0, 500.0).unwrap();
        let tok1 = reg.arm_deadline(1100.0);
        let tok2 = reg.arm_deadline(1200.0);
        assert_ne!(tok1, tok2);
        // Cancel first token only; second deadline remains live.
        assert!(reg.cancel_deadline(tok1));
        assert!(!reg.cancel_deadline(tok1));
        assert!(reg.start(1000.0));
        assert_eq!(reg.begin_tick(1000.0, true), Some(false));
        assert_eq!(reg.collect_due_jobs(1000.0, true), vec!["a".to_string()]);
        // In-flight job defers on next due tick.
        assert_eq!(reg.begin_tick(2000.0, true), Some(true));
        assert_eq!(reg.pop_due_deadline(2000.0), Some(tok2));
        assert_eq!(reg.pop_due_deadline(2000.0), None);
        assert_eq!(reg.collect_due_jobs(2000.0, true), vec!["b".to_string()]);
        assert_eq!(reg.metrics.deferred, 1.0);
        reg.finish_job("a", 0, false, 2001.0, true);
        let snap = reg.snapshot();
        assert_eq!(snap.jobs[0].completed, 0.0);
        assert!(!snap.jobs[0].in_flight);

        // Two independent deadlines both fire at their exact due times without colliding.
        let tok_late = reg.arm_deadline(5000.0);
        let tok_early = reg.arm_deadline(3000.0);
        assert_ne!(tok_late, tok_early);
        assert_eq!(reg.begin_tick(2999.0, false), Some(false));
        assert_eq!(reg.pop_due_deadline(2999.0), None);
        assert_eq!(reg.begin_tick(3000.0, false), Some(true));
        assert_eq!(reg.pop_due_deadline(3000.0), Some(tok_early));
        assert_eq!(reg.pop_due_deadline(3000.0), None);
        assert_eq!(reg.begin_tick(4999.0, false), Some(false));
        assert_eq!(reg.begin_tick(5000.0, false), Some(true));
        assert_eq!(reg.pop_due_deadline(5000.0), Some(tok_late));
        assert_eq!(reg.pop_due_deadline(5000.0), None);
    }

    #[test]
    fn raid_begin_picks_newest_updated_at_and_record_preserves_none_hp() {
        let mk = |updated_at: f64, hp: Option<f64>| RaidRecord {
            version: 1,
            key: "raid:10372".to_string(),
            boss_template_id: 10372.0,
            raid_instance_id: None,
            status: "active".to_string(),
            hp,
            has_max_hp: false,
            max_hp: None,
            participants: None,
            combat_participant_ids: None,
            revision: 1.0,
            updated_at,
            winner_party_id: None,
            defeated_at: None,
            external_engaged: false,
            reset_at: None,
            remaining_hp_ratio: None,
            failure_reason: None,
            failed_at: None,
            has_failed_party_id: false,
            failed_party_id: None,
        };

        // Case 1: authoritative is newer than party_snapshot.
        let mut s1 = RaidEncounterStore::new();
        let out1 = s1
            .begin(
                None,
                &RaidBeginInput {
                    boss_template_id: 10372.0,
                    target_npc_id: 10372.0,
                    instance_id: None,
                    world_unavailable: false,
                    external_engaged: false,
                    timestamp: 1000.0,
                    authoritative: Some(mk(500.0, Some(50000.0))),
                    party_snapshot: Some(mk(200.0, Some(80000.0))),
                },
            )
            .unwrap();
        assert_eq!(out1.payload_action, 1);
        assert_eq!(out1.record.updated_at, 500.0);
        assert_eq!(out1.record.hp, Some(50000.0));

        // Case 2: party_snapshot is newer than authoritative.
        let mut s2 = RaidEncounterStore::new();
        let out2 = s2
            .begin(
                None,
                &RaidBeginInput {
                    boss_template_id: 10372.0,
                    target_npc_id: 10372.0,
                    instance_id: None,
                    world_unavailable: false,
                    external_engaged: false,
                    timestamp: 1000.0,
                    authoritative: Some(mk(200.0, Some(80000.0))),
                    party_snapshot: Some(mk(500.0, Some(50000.0))),
                },
            )
            .unwrap();
        assert_eq!(out2.payload_action, 2);
        assert_eq!(out2.record.updated_at, 500.0);
        assert_eq!(out2.record.hp, Some(50000.0));

        // hp: None stays None when both encounter_hp and debug_remaining_hp are NaN.
        let mut s3 = RaidEncounterStore::new();
        let begun = s3
            .begin(
                None,
                &RaidBeginInput {
                    boss_template_id: 10372.0,
                    target_npc_id: 10372.0,
                    instance_id: None,
                    world_unavailable: false,
                    external_engaged: false,
                    timestamp: 1000.0,
                    authoritative: None,
                    party_snapshot: None,
                },
            )
            .unwrap()
            .record;
        assert_eq!(begun.hp, None);
        let rec = s3
            .record(
                None,
                "p1",
                &begun,
                false,
                f64::NAN,
                f64::NAN,
                f64::NAN,
                1001.0,
                &[1.0],
            )
            .unwrap()
            .record;
        assert_eq!(rec.hp, None);
    }

    #[test]
    fn raid_encounter_lifecycle_and_staged_ack() {
        let mut store = RaidEncounterStore::new();
        let begin_in = RaidBeginInput {
            boss_template_id: 10372.0,
            target_npc_id: 10372.0,
            instance_id: None,
            world_unavailable: false,
            external_engaged: false,
            timestamp: 100.0,
            authoritative: None,
            party_snapshot: None,
        };
        assert!(!store.stage_begin("raid:10372", "tx1", &[1.0, 2.0]).unwrap());
        let begun = store.begin(Some("tx1"), &begin_in).unwrap().record;
        let rec = store
            .record(
                Some("tx1"),
                "p1",
                &begun,
                false,
                25000.0,
                100000.0,
                25000.0,
                101.0,
                &[1.0, 2.0],
            )
            .unwrap()
            .record;
        // Partial ACK must not commit or clear pending.
        assert!(store.acknowledge("tx1", 1.0, true).is_none());
        let closed = store.acknowledge("tx1", 2.0, true).unwrap();
        assert_eq!(closed, ("raid:10372".to_string(), true));

        let fail_out = store
            .fail(None, Some("p1"), &rec, 100000.0, 102.0, "party_death")
            .unwrap();
        assert_eq!(fail_out.failed.status, "failed");
        assert_eq!(fail_out.failed.remaining_hp_ratio, Some(0.25));
        assert!(fail_out.clear_stored_payload);

        let restored = store.begin(None, &begin_in).unwrap().record;
        assert_eq!(restored.hp, Some(100000.0));
        assert_eq!(restored.combat_participant_ids, Some(vec![]));
    }

    #[test]
    fn global_chat_rate_limits_and_utf16_slice() {
        let mut chat = GlobalChatStore::new();
        let check = chat.begin_send(1.0, "death", 0.0, false, true, 900_000.0);
        assert!(check.ok);
        let commit = chat.commit_send(
            1.0,
            "death",
            &["Line A".to_string(), "Line B".to_string()],
            None,
            0.0,
            180_000.0,
            0.0,
            0.0,
        );
        assert_eq!(commit.text, "Line A");
        assert!(!chat.available(2.0, "roads", 1000.0, false, true, 900_000.0));
        assert!(!chat.available(2.0, "death", 180_000.0, false, true, 900_000.0));
        assert!(chat.available(2.0, "roads", 180_000.0, false, true, 900_000.0));
        assert!(!chat.available(1.0, "roads", 180_000.0, false, true, 900_000.0));

        let long_s = "😀".repeat(80);
        assert_eq!(js_str_slice_120(&long_s).encode_utf16().count(), 120);
    }
}
