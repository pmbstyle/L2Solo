//! Pure-safe Rust domain kernels & stateful scheduler engines for
//! `ColdSimulationKernel`.
//!
//! Zero external dependencies, zero `napi` dependencies, deterministic across
//! platforms, and safe for `worker_threads`.

use crate::{f64_cmp_asc, js_max, js_min};
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};

const NONE_SLOT: u32 = u32::MAX;
const NONE_POS: usize = usize::MAX;
const HELD_POS: usize = usize::MAX - 1;

const FLAG_FOR_PLAYER: u8 = 1;
const FLAG_MEETING_TRAVEL: u8 = 2;
const FLAG_LEAD: u8 = 4;

pub const FAULT_LOGGED_MESSAGES: usize = 4;
pub const STEP_LEAD_RISE: f64 = 0.25;
pub const STEP_LEAD_FALL: f64 = 0.02;
pub const STEP_LEAD_MAX_MS: f64 = 5_000.0;
pub const PLAYER_FLUSH_TARGET_MS: f64 = 250.0;
pub const HUNTING_TRAVEL_MS: f64 = 30_000.0;

pub const BACKOFF_MS: [f64; 4] = [1_000.0, 5_000.0, 30_000.0, 120_000.0];
pub const QUARANTINE_AFTER: u32 = 5;
pub const QUARANTINE_MS: f64 = 10.0 * 60.0 * 1_000.0;

pub const STEP_LATENESS_BOUNDS_MS: [f64; 10] = [
    0.0, 100.0, 250.0, 500.0, 1_000.0, 2_000.0, 5_000.0, 10_000.0, 30_000.0, 60_000.0,
];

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
fn norm_num_or_zero(v: f64) -> f64 {
    if v.is_nan() {
        0.0
    } else {
        v
    }
}

#[inline]
fn norm_finite_or_zero(v: f64) -> f64 {
    if v.is_finite() {
        v
    } else {
        0.0
    }
}

#[inline]
fn format_id_key(id: f64) -> String {
    let v = if id == 0.0 || id.is_nan() { 0.0 } else { id };
    format!("{v}")
}

#[inline]
pub fn step_lateness_bucket_of(late_ms: f64) -> usize {
    let ms = if late_ms.is_nan() {
        0.0
    } else {
        js_max(0.0, late_ms)
    };
    for (idx, &bound) in STEP_LATENESS_BOUNDS_MS.iter().enumerate() {
        if ms <= bound {
            return idx;
        }
    }
    STEP_LATENESS_BOUNDS_MS.len()
}

// ============================================================================
// 1. DueHeapCore (Binary Min-Heap with 3 Derived Priority Heads & Scan/Hold)
// ============================================================================

#[derive(Clone, Copy, Debug)]
struct HeapSlot {
    due_at: f64,
    character_id: f64,
    flags: u8,
    active: bool,
}

#[derive(Debug, Default)]
pub struct DueHeapCore {
    slots: Vec<HeapSlot>,
    positions: Vec<usize>,
    free_slots: Vec<u32>,
    heap: Vec<u32>,
    player_heads: Vec<u32>,
    meeting_heads: Vec<u32>,
    lead_heads: Vec<u32>,
    held_slots: Vec<u32>,
}

impl DueHeapCore {
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn len(&self) -> u32 {
        self.heap.len() as u32
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.heap.is_empty()
    }

    #[inline]
    fn compare_slots(&self, a_slot: u32, b_slot: u32) -> Ordering {
        let a = &self.slots[a_slot as usize];
        let b = &self.slots[b_slot as usize];
        f64_cmp_asc(a.due_at, b.due_at).then_with(|| f64_cmp_asc(a.character_id, b.character_id))
    }

    #[inline]
    fn place(&mut self, index: usize, slot: u32) {
        self.heap[index] = slot;
        self.positions[slot as usize] = index;
    }

    fn refresh_heads(&mut self, mut index: usize) {
        let len = self.heap.len();
        if len == 0 {
            return;
        }
        if index >= len {
            index = (len - 1) / 2;
        }
        loop {
            let own_slot = self.heap[index];
            let own_flags = self.slots[own_slot as usize].flags;
            let mut player = if (own_flags & FLAG_FOR_PLAYER) != 0 {
                own_slot
            } else {
                NONE_SLOT
            };
            let mut meeting = if (own_flags & FLAG_MEETING_TRAVEL) != 0 {
                own_slot
            } else {
                NONE_SLOT
            };
            let mut lead = if (own_flags & FLAG_LEAD) != 0 {
                own_slot
            } else {
                NONE_SLOT
            };
            let left = index * 2 + 1;
            for child in left..=(left + 1) {
                if child >= len {
                    break;
                }
                let cp = self.player_heads[child];
                if cp != NONE_SLOT
                    && (player == NONE_SLOT || self.compare_slots(cp, player) == Ordering::Less)
                {
                    player = cp;
                }
                let cm = self.meeting_heads[child];
                if cm != NONE_SLOT
                    && (meeting == NONE_SLOT || self.compare_slots(cm, meeting) == Ordering::Less)
                {
                    meeting = cm;
                }
                let cl = self.lead_heads[child];
                if cl != NONE_SLOT
                    && (lead == NONE_SLOT || self.compare_slots(cl, lead) == Ordering::Less)
                {
                    lead = cl;
                }
            }
            self.player_heads[index] = player;
            self.meeting_heads[index] = meeting;
            self.lead_heads[index] = lead;
            if index == 0 {
                break;
            }
            index = (index - 1) / 2;
        }
    }

    fn up(&mut self, mut index: usize) {
        let slot = self.heap[index];
        let start = index;
        while index > 0 {
            let parent = (index - 1) / 2;
            let parent_slot = self.heap[parent];
            if self.compare_slots(parent_slot, slot) != Ordering::Greater {
                break;
            }
            self.place(index, parent_slot);
            index = parent;
        }
        self.place(index, slot);
        self.refresh_heads(start);
    }

    fn down(&mut self, mut index: usize) {
        let slot = self.heap[index];
        let len = self.heap.len();
        loop {
            let left = index * 2 + 1;
            if left >= len {
                break;
            }
            let right = left + 1;
            let mut next = left;
            if right < len && self.compare_slots(self.heap[right], self.heap[left]) == Ordering::Less
            {
                next = right;
            }
            if self.compare_slots(slot, self.heap[next]) != Ordering::Greater {
                break;
            }
            let next_slot = self.heap[next];
            self.place(index, next_slot);
            index = next;
        }
        self.place(index, slot);
        self.refresh_heads(index);
    }

    fn push_existing_slot(&mut self, slot: u32) {
        let idx = self.heap.len();
        self.heap.push(slot);
        self.player_heads.push(NONE_SLOT);
        self.meeting_heads.push(NONE_SLOT);
        self.lead_heads.push(NONE_SLOT);
        self.positions[slot as usize] = idx;
        self.up(idx);
    }

    pub fn push(
        &mut self,
        due_at: f64,
        character_id: f64,
        for_player: bool,
        meeting_travel: bool,
        lead: bool,
    ) -> u32 {
        let flags = (if for_player { FLAG_FOR_PLAYER } else { 0 })
            | (if meeting_travel {
                FLAG_MEETING_TRAVEL
            } else {
                0
            })
            | (if lead { FLAG_LEAD } else { 0 });
        let entry = HeapSlot {
            due_at: norm_num_or_zero(due_at),
            character_id: norm_num_or_zero(character_id),
            flags,
            active: true,
        };
        let slot = if let Some(reused) = self.free_slots.pop() {
            self.slots[reused as usize] = entry;
            self.positions[reused as usize] = NONE_POS;
            reused
        } else {
            let id = self.slots.len() as u32;
            self.slots.push(entry);
            self.positions.push(NONE_POS);
            id
        };
        self.push_existing_slot(slot);
        slot
    }

    fn unlink_heap_index(&mut self, index: usize) {
        let last = self.heap.pop().expect("heap non-empty");
        let new_len = self.heap.len();
        if new_len > 0 {
            self.refresh_heads((new_len - 1) / 2);
        }
        self.player_heads.truncate(new_len);
        self.meeting_heads.truncate(new_len);
        self.lead_heads.truncate(new_len);
        if index < new_len {
            self.place(index, last);
            if index > 0
                && self.compare_slots(last, self.heap[(index - 1) / 2]) == Ordering::Less
            {
                self.up(index);
            } else {
                self.down(index);
            }
        }
    }

    fn remove_from_heap_keep_slot(&mut self, slot: u32) -> bool {
        let idx = slot as usize;
        if idx >= self.slots.len() || !self.slots[idx].active {
            return false;
        }
        let pos = self.positions[idx];
        if pos >= self.heap.len() {
            return false;
        }
        self.positions[idx] = HELD_POS;
        self.unlink_heap_index(pos);
        true
    }

    pub fn remove(&mut self, slot: u32) -> bool {
        let idx = slot as usize;
        if idx >= self.slots.len() || !self.slots[idx].active {
            return false;
        }
        let pos = self.positions[idx];
        self.slots[idx].active = false;
        self.positions[idx] = NONE_POS;
        if pos == HELD_POS {
            return true;
        }
        if pos == NONE_POS || pos >= self.heap.len() {
            self.free_slots.push(slot);
            return false;
        }
        self.unlink_heap_index(pos);
        self.free_slots.push(slot);
        true
    }

    pub fn pop(&mut self) -> Option<u32> {
        let first = self.heap.first().copied()?;
        self.remove(first);
        Some(first)
    }

    #[inline]
    pub fn peek(&self) -> Option<u32> {
        self.heap.first().copied()
    }

    #[inline]
    pub fn peek_player(&self) -> Option<u32> {
        let s = *self.player_heads.first()?;
        if s == NONE_SLOT { None } else { Some(s) }
    }

    #[inline]
    pub fn peek_meeting(&self) -> Option<u32> {
        let s = *self.meeting_heads.first()?;
        if s == NONE_SLOT { None } else { Some(s) }
    }

    #[inline]
    pub fn peek_lead(&self) -> Option<u32> {
        let s = *self.lead_heads.first()?;
        if s == NONE_SLOT { None } else { Some(s) }
    }

    #[inline]
    pub fn peek_due_at(&self) -> Option<f64> {
        let s = self.peek()?;
        Some(self.slots[s as usize].due_at)
    }

    #[inline]
    fn start_at(&self, slot: u32, step_lead_ms: f64) -> f64 {
        let s = &self.slots[slot as usize];
        if (s.flags & FLAG_LEAD) != 0 {
            s.due_at - step_lead_ms
        } else {
            s.due_at
        }
    }

    pub fn next_start_at(&self, step_lead_ms: f64) -> f64 {
        let mut min_start = f64::INFINITY;
        if let Some(head) = self.peek() {
            min_start = js_min(min_start, self.start_at(head, step_lead_ms));
        }
        if let Some(lead) = self.peek_lead() {
            min_start = js_min(min_start, self.start_at(lead, step_lead_ms));
        }
        min_start
    }

    pub fn pop_due(&mut self, now: f64, limit: u32) -> Vec<u32> {
        if now.is_nan() {
            return Vec::new();
        }
        let mut out = Vec::new();
        while (out.len() as u32) < limit {
            let Some(head) = self.peek() else {
                break;
            };
            if self.slots[head as usize].due_at > now {
                break;
            }
            if let Some(popped) = self.pop() {
                out.push(popped);
            }
        }
        out
    }

    pub fn begin_due_scan(&mut self) {
        self.finish_due_scan();
    }

    pub fn next_due_candidate(
        &mut self,
        timestamp: f64,
        step_lead_ms: f64,
        allow_meeting: bool,
    ) -> Option<u32> {
        let start_by = timestamp + step_lead_ms;
        while !self.heap.is_empty() {
            let waiting = self.peek_player();
            let transit = if allow_meeting {
                self.peek_meeting()
            } else {
                None
            };
            let head = if let Some(w) = waiting {
                if self.start_at(w, step_lead_ms) <= timestamp {
                    w
                } else if let Some(t) = transit {
                    if self.start_at(t, step_lead_ms) <= timestamp {
                        t
                    } else {
                        self.heap[0]
                    }
                } else {
                    self.heap[0]
                }
            } else if let Some(t) = transit {
                if self.start_at(t, step_lead_ms) <= timestamp {
                    t
                } else {
                    self.heap[0]
                }
            } else {
                self.heap[0]
            };

            if self.slots[head as usize].due_at > start_by {
                break;
            }
            if self.start_at(head, step_lead_ms) > timestamp {
                if self.remove_from_heap_keep_slot(head) {
                    self.held_slots.push(head);
                }
                continue;
            }
            self.remove(head);
            return Some(head);
        }
        None
    }

    pub fn finish_due_scan(&mut self) {
        if self.held_slots.is_empty() {
            return;
        }
        let held = std::mem::take(&mut self.held_slots);
        for slot in held {
            let idx = slot as usize;
            if idx < self.slots.len() && self.slots[idx].active && self.positions[idx] == HELD_POS
            {
                self.push_existing_slot(slot);
            } else if idx < self.slots.len() && !self.slots[idx].active {
                self.free_slots.push(slot);
            }
        }
    }
}

// ============================================================================
// 2. KernelEngineCore (Faults, Lead/Lateness, Flush Planner, Ack Batch Engine)
// ============================================================================

#[derive(Clone, Debug)]
pub struct FaultEntry {
    pub count: u32,
    pub hold_until: f64,
    pub logged: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct FaultOutcome {
    pub hold_until: f64,
    pub should_log: bool,
    pub quarantined_now: bool,
    pub count: u32,
    pub quarantine_ms: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FaultCounts {
    pub fault_backoff: u32,
    pub fault_quarantined: u32,
}

#[derive(Clone, Debug)]
pub struct FailuresSnapshot {
    pub worker_faults: u32,
    pub faults_by_stage: Vec<(String, u32)>,
    pub fault_backoff: u32,
    pub fault_quarantined: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StepLateMax {
    pub max_ms: f64,
    pub character_id: f64,
    pub event_wait_ms: f64,
}

impl Default for StepLateMax {
    fn default() -> Self {
        Self {
            max_ms: 0.0,
            character_id: 0.0,
            event_wait_ms: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScheduleParams {
    pub due_at: f64,
    pub lead: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FlushDueDecision {
    pub should_flush: bool,
    pub force: bool,
    pub reason: String,
    pub limit: u32,
}

#[derive(Clone, Debug)]
pub struct FlushItemIn {
    pub idx: u32,
    pub character_id: f64,
    pub priority_rank: u32,
    pub enqueued_at: f64,
    pub atomic_group_id: Option<String>,
    pub atomic_group_member_count: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlushGroupPlan {
    pub member_indices: Vec<u32>,
    pub atomic_group_member_count: u32,
}

#[derive(Clone, Debug)]
pub struct FlushPackItemIn {
    pub idx: u32,
    pub character_id: f64,
    pub priority_rank: u32,
    pub enqueued_at: f64,
    pub atomic_group_id: Option<String>,
    pub atomic_group_member_count: u32,
    pub byte_size: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FlushBatchPlanOut {
    pub ordered_groups: Vec<FlushGroupPlan>,
    pub needs_slow_path: bool,
    pub fast_admitted_indices: Vec<u32>,
    pub fast_proposal_bytes: Vec<f64>,
    pub fast_item_bytes: f64,
}

#[derive(Clone, Debug)]
pub struct CommitAckIn {
    pub character_id: f64,
    pub ok: bool,
    pub has_committed: bool,
    pub started_at: f64,
    pub late_from: f64,
    pub raw_event_wait_ms: f64,
    pub party_id: String,
    pub review_steps: Vec<String>,
    pub has_economy_plan: bool,
    pub has_buff_offer: bool,
    pub is_stale_refusal: bool,
    pub checkpoint_ok: bool,
    pub already_commanding: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitAckAction {
    pub idx: u32,
    pub mode: String, // "committed" | "unbuilt" | "refused"
    pub forget_sent_plan: bool,
    pub start_review: bool,
    pub review_plan: bool,
    pub review_buff: bool,
    pub review_training: bool,
    pub refuse_checkpoint: bool,
    pub reviews_skipped: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitAckBatchOut {
    pub actions: Vec<CommitAckAction>,
    pub stale_delta: u32,
    pub steps_refused_delta: u32,
    pub ack_unbuilt_delta: u32,
    pub reviews_skipped_delta: u32,
}

#[derive(Debug)]
pub struct KernelEngineCore {
    pub max_batch: u32,
    pub max_in_flight: u32,
    pub flush_target_ms: f64,
    pub flush_hard_ms: f64,
    pub party_min_size: u32,
    pub max_atomic_party_size: u32,
    pub player: bool,
    pub stopping: bool,

    checkpoint_errors: HashSet<u64>,
    faults: HashMap<String, FaultEntry>,
    pub worker_faults: u32,
    faults_by_stage: BTreeMap<String, u32>,

    pub step_lead_ms: f64,
    step_late: [u32; 11],
    step_late_max: StepLateMax,

    pub solo_steps: u32,
    pub solo_rounds: u32,
    pub solo_hunt_ms: f64,
    solo_ended: BTreeMap<String, u32>,
}

impl KernelEngineCore {
    pub fn new(
        max_batch: f64,
        max_in_flight: f64,
        flush_target_ms: f64,
        flush_hard_ms: f64,
        party_min_size: f64,
        max_atomic_party_size: f64,
    ) -> Self {
        let mb = clamp_u32(max_batch, 1, 64, 64);
        let mif = clamp_u32(max_in_flight, 1, 128, 32);
        let ft = if flush_target_ms.is_finite() && flush_target_ms != 0.0 {
            js_max(100.0, flush_target_ms)
        } else {
            2_000.0
        };
        let fh = if flush_hard_ms.is_finite() && flush_hard_ms != 0.0 {
            js_max(ft, flush_hard_ms)
        } else {
            js_max(ft, 5_000.0)
        };
        let pms = if party_min_size.is_finite() && party_min_size >= 2.0 {
            party_min_size as u32
        } else {
            2
        };
        let maps = clamp_u32(max_atomic_party_size, pms, mb, clamp_u32(5.0, pms, mb, mb));
        Self {
            max_batch: mb,
            max_in_flight: mif,
            flush_target_ms: ft,
            flush_hard_ms: fh,
            party_min_size: pms,
            max_atomic_party_size: maps,
            player: false,
            stopping: false,
            checkpoint_errors: HashSet::new(),
            faults: HashMap::new(),
            worker_faults: 0,
            faults_by_stage: BTreeMap::new(),
            step_lead_ms: 0.0,
            step_late: [0; 11],
            step_late_max: StepLateMax::default(),
            solo_steps: 0,
            solo_rounds: 0,
            solo_hunt_ms: 0.0,
            solo_ended: BTreeMap::new(),
        }
    }

    pub fn set_max_in_flight(&mut self, value: f64) -> u32 {
        self.max_in_flight = clamp_u32(value, 1, 128, self.max_in_flight);
        self.max_in_flight
    }

    pub fn set_pressure(&mut self, max_in_flight: f64, player: bool) -> u32 {
        self.player = player;
        self.set_max_in_flight(max_in_flight)
    }

    pub fn refuse_checkpoint(&mut self, id: f64) -> bool {
        let key = f64_key(norm_num_or_zero(id));
        if self.checkpoint_errors.contains(&key) || self.checkpoint_errors.len() >= 32 {
            return false;
        }
        self.checkpoint_errors.insert(key);
        true
    }

    pub fn has_checkpoint_error(&self, id: f64) -> bool {
        self.checkpoint_errors.contains(&f64_key(norm_num_or_zero(id)))
    }

    pub fn record_fault(
        &mut self,
        key: String,
        message: String,
        stage: String,
        now: f64,
    ) -> FaultOutcome {
        self.worker_faults = self.worker_faults.saturating_add(1);
        *self.faults_by_stage.entry(stage).or_insert(0) += 1;
        let entry = self.faults.entry(key).or_insert_with(|| FaultEntry {
            count: 0,
            hold_until: 0.0,
            logged: Vec::new(),
        });
        entry.count = entry.count.saturating_add(1);
        let quarantined = entry.count >= QUARANTINE_AFTER;
        let delay = if quarantined {
            QUARANTINE_MS
        } else {
            BACKOFF_MS[(entry.count.min(BACKOFF_MS.len() as u32) - 1) as usize]
        };
        entry.hold_until = now + delay;
        let should_log =
            !entry.logged.contains(&message) && entry.logged.len() < FAULT_LOGGED_MESSAGES;
        if should_log {
            entry.logged.push(message);
        }
        FaultOutcome {
            hold_until: entry.hold_until,
            should_log,
            quarantined_now: entry.count == QUARANTINE_AFTER,
            count: entry.count,
            quarantine_ms: QUARANTINE_MS,
        }
    }

    pub fn clear_fault(&mut self, key: &str) -> bool {
        if self.faults.is_empty() {
            return false;
        }
        self.faults.remove(key).is_some()
    }

    pub fn fault_hold_until(&self, key: &str) -> f64 {
        if self.faults.is_empty() {
            return 0.0;
        }
        self.faults
            .get(key)
            .map(|e| norm_finite_or_zero(e.hold_until))
            .unwrap_or(0.0)
    }

    pub fn get_fault(&self, key: &str) -> Option<&FaultEntry> {
        self.faults.get(key)
    }

    pub fn fault_size(&self) -> u32 {
        self.faults.len() as u32
    }

    pub fn fault_counts(&self) -> FaultCounts {
        let mut fault_backoff = 0u32;
        let mut fault_quarantined = 0u32;
        for entry in self.faults.values() {
            if entry.count >= QUARANTINE_AFTER {
                fault_quarantined += 1;
            } else {
                fault_backoff += 1;
            }
        }
        FaultCounts {
            fault_backoff,
            fault_quarantined,
        }
    }

    pub fn failures_snapshot(&self) -> FailuresSnapshot {
        let counts = self.fault_counts();
        FailuresSnapshot {
            worker_faults: self.worker_faults,
            faults_by_stage: self
                .faults_by_stage
                .iter()
                .map(|(k, v)| (k.clone(), *v))
                .collect(),
            fault_backoff: counts.fault_backoff,
            fault_quarantined: counts.fault_quarantined,
        }
    }

    pub fn compute_schedule_params(
        &self,
        bot_key: &str,
        due_at: f64,
        now: f64,
        mut lead: bool,
    ) -> ScheduleParams {
        let hold_until = self.fault_hold_until(bot_key);
        let due = if due_at.is_nan() || due_at == 0.0 {
            now
        } else {
            due_at
        };
        let effective_due = if hold_until > (if lead { due - self.step_lead_ms } else { due }) {
            lead = false;
            js_max(due, hold_until)
        } else {
            due
        };
        let final_due = if effective_due.is_nan() || effective_due == 0.0 {
            now
        } else {
            effective_due
        };
        ScheduleParams {
            due_at: final_due.ceil(),
            lead,
        }
    }

    pub fn note_step_late(
        &mut self,
        now: f64,
        from: f64,
        character_id: f64,
        event_wait_ms: f64,
    ) {
        if !from.is_finite() || from <= 0.0 {
            return;
        }
        let late_ms = js_max(0.0, now - from - event_wait_ms);
        let bucket = step_lateness_bucket_of(late_ms);
        self.step_late[bucket] = self.step_late[bucket].saturating_add(1);
        if late_ms > self.step_late_max.max_ms {
            self.step_late_max = StepLateMax {
                max_ms: late_ms,
                character_id,
                event_wait_ms,
            };
        }
    }

    pub fn take_step_late_max(&mut self) -> StepLateMax {
        let out = self.step_late_max;
        self.step_late_max = StepLateMax::default();
        out
    }

    pub fn measure_step_lead(&mut self, sample_ms: f64) {
        if !sample_ms.is_finite() {
            return;
        }
        let rate = if sample_ms > self.step_lead_ms {
            STEP_LEAD_RISE
        } else {
            STEP_LEAD_FALL
        };
        let next = self.step_lead_ms + (sample_ms - self.step_lead_ms) * rate;
        self.step_lead_ms = crate::clamp(next, 0.0, STEP_LEAD_MAX_MS);
    }

    pub fn step_late(&self) -> Vec<u32> {
        self.step_late.to_vec()
    }

    pub fn record_solo_window_step(
        &mut self,
        hunting_round: bool,
        in_party: bool,
        rounds: u32,
        next_resolve_at: f64,
        first_timestamp: f64,
        ended: Option<String>,
    ) {
        if !hunting_round || in_party {
            return;
        }
        self.solo_steps = self.solo_steps.saturating_add(1);
        self.solo_rounds = self.solo_rounds.saturating_add(rounds.max(1));
        let delta = norm_num_or_zero(next_resolve_at) - first_timestamp;
        if delta > 0.0 {
            self.solo_hunt_ms += delta;
        }
        if let Some(reason) = ended.filter(|s| !s.is_empty()) {
            *self.solo_ended.entry(reason).or_insert(0) += 1;
        }
    }

    pub fn solo_window_snapshot(&self) -> (u32, u32, f64, Vec<(String, u32)>) {
        (
            self.solo_steps,
            self.solo_rounds,
            self.solo_hunt_ms,
            self.solo_ended
                .iter()
                .map(|(k, v)| (k.clone(), *v))
                .collect(),
        )
    }

    pub fn decide_flush_due(
        &self,
        now: f64,
        dirty_count: u32,
        oldest_enqueued_at: f64,
        in_flight_count: u32,
        commanding_count: u32,
        party_capacity_blocked: bool,
    ) -> FlushDueDecision {
        if dirty_count == 0 {
            return FlushDueDecision {
                should_flush: false,
                force: false,
                reason: String::new(),
                limit: 0,
            };
        }
        let age_ms = now - oldest_enqueued_at;
        let occupied = in_flight_count.saturating_add(commanding_count);
        if occupied >= self.max_in_flight || party_capacity_blocked {
            return FlushDueDecision {
                should_flush: true,
                force: false,
                reason: "capacity".to_string(),
                limit: self.max_in_flight,
            };
        }
        if dirty_count >= self.max_batch {
            return FlushDueDecision {
                should_flush: true,
                force: false,
                reason: "batch".to_string(),
                limit: self.max_batch,
            };
        }
        if dirty_count >= self.max_in_flight.div_ceil(2) {
            return FlushDueDecision {
                should_flush: true,
                force: false,
                reason: "half_window".to_string(),
                limit: self.max_batch,
            };
        }
        if age_ms >= self.flush_hard_ms {
            return FlushDueDecision {
                should_flush: true,
                force: true,
                reason: "hard_age".to_string(),
                limit: self.max_batch,
            };
        }
        let target = if self.player {
            js_min(self.flush_target_ms, PLAYER_FLUSH_TARGET_MS)
        } else {
            self.flush_target_ms
        };
        if age_ms >= target {
            return FlushDueDecision {
                should_flush: true,
                force: false,
                reason: "target_age".to_string(),
                limit: self.max_batch,
            };
        }
        FlushDueDecision {
            should_flush: false,
            force: false,
            reason: String::new(),
            limit: 0,
        }
    }

    pub fn plan_flush_groups(
        &self,
        items: &[FlushItemIn],
        timestamp: f64,
        filter_priority_rank: i32,
        force: bool,
    ) -> Vec<FlushGroupPlan> {
        let mut eligible: Vec<&FlushItemIn> = items
            .iter()
            .filter(|item| {
                force
                    || filter_priority_rank < 0
                    || item.priority_rank as i32 == filter_priority_rank
                    || (timestamp - item.enqueued_at) >= self.flush_hard_ms
            })
            .collect();

        eligible.sort_by(|a, b| {
            a.priority_rank
                .cmp(&b.priority_rank)
                .then_with(|| f64_cmp_asc(a.enqueued_at, b.enqueued_at))
        });

        let mut visited: HashSet<u64> = HashSet::with_capacity(eligible.len());
        let mut groups = Vec::new();
        for item in &eligible {
            let key = f64_key(item.character_id);
            if visited.contains(&key) {
                continue;
            }
            if let Some(ref gid) = item.atomic_group_id {
                let mut member_indices = Vec::new();
                for other in &eligible {
                    if other.atomic_group_id.as_deref() == Some(gid.as_str()) {
                        visited.insert(f64_key(other.character_id));
                        member_indices.push(other.idx);
                    }
                }
                groups.push(FlushGroupPlan {
                    member_indices,
                    atomic_group_member_count: item.atomic_group_member_count,
                });
            } else {
                visited.insert(key);
                groups.push(FlushGroupPlan {
                    member_indices: vec![item.idx],
                    atomic_group_member_count: 0,
                });
            }
        }
        groups
    }

    #[allow(clippy::too_many_arguments)]
    pub fn pack_flush_batch(
        &self,
        items: &[FlushPackItemIn],
        timestamp: f64,
        limit: u32,
        filter_priority_rank: i32,
        force: bool,
        max_expedition_members: u32,
        protocol_max_batch: u32,
        empty_payload_bytes: f64,
        payload_limit_bytes: f64,
        dev_diag: bool,
    ) -> FlushBatchPlanOut {
        let base_items: Vec<FlushItemIn> = items
            .iter()
            .map(|it| FlushItemIn {
                idx: it.idx,
                character_id: it.character_id,
                priority_rank: it.priority_rank,
                enqueued_at: it.enqueued_at,
                atomic_group_id: it.atomic_group_id.clone(),
                atomic_group_member_count: it.atomic_group_member_count,
            })
            .collect();
        let ordered_groups =
            self.plan_flush_groups(&base_items, timestamp, filter_priority_rank, force);
        let mut fast_admitted_indices = Vec::new();
        let mut fast_proposal_bytes = Vec::new();
        let mut fast_item_bytes = 0.0_f64;

        for group in &ordered_groups {
            let g_len = group.member_indices.len();
            let atomic_burst = fast_admitted_indices.is_empty()
                && g_len <= protocol_max_batch as usize
                && g_len <= max_expedition_members as usize
                && group.atomic_group_member_count as usize == g_len;
            if fast_admitted_indices.len() + g_len > limit as usize && !atomic_burst {
                break;
            }
            let mut g_item_bytes = 0.0_f64;
            for &idx in &group.member_indices {
                if let Some(item) = items.get(idx as usize) {
                    g_item_bytes += item.byte_size;
                }
            }
            let g_payload =
                empty_payload_bytes + g_item_bytes + (g_len.saturating_sub(1) as f64);
            if g_payload > payload_limit_bytes {
                return FlushBatchPlanOut {
                    ordered_groups,
                    needs_slow_path: true,
                    fast_admitted_indices: Vec::new(),
                    fast_proposal_bytes: Vec::new(),
                    fast_item_bytes: 0.0,
                };
            }
            let cand_count = fast_admitted_indices.len() + g_len;
            let cand_item_bytes = fast_item_bytes + g_item_bytes;
            let cand_payload =
                empty_payload_bytes + cand_item_bytes + (cand_count.saturating_sub(1) as f64);
            if cand_payload > payload_limit_bytes {
                if dev_diag {
                    return FlushBatchPlanOut {
                        ordered_groups,
                        needs_slow_path: true,
                        fast_admitted_indices: Vec::new(),
                        fast_proposal_bytes: Vec::new(),
                        fast_item_bytes: 0.0,
                    };
                }
                break;
            }
            for &idx in &group.member_indices {
                fast_admitted_indices.push(idx);
                if let Some(item) = items.get(idx as usize) {
                    fast_proposal_bytes.push(item.byte_size);
                }
            }
            fast_item_bytes = cand_item_bytes;
        }

        FlushBatchPlanOut {
            ordered_groups,
            needs_slow_path: false,
            fast_admitted_indices,
            fast_proposal_bytes,
            fast_item_bytes,
        }
    }

    pub fn process_commit_acks(
        &mut self,
        acks: &[CommitAckIn],
        now: f64,
        mut occupied_slots: u32,
        dev_diag: bool,
    ) -> CommitAckBatchOut {
        let mut sampled_parties: HashSet<String> = HashSet::new();
        let mut actions = Vec::with_capacity(acks.len());
        let mut stale_delta = 0u32;
        let mut steps_refused_delta = 0u32;
        let mut ack_unbuilt_delta = 0u32;
        let mut reviews_skipped_delta = 0u32;

        for (idx, ack) in acks.iter().enumerate() {
            occupied_slots = occupied_slots.saturating_sub(1);
            let elapsed_ms = js_max(0.0, now - ack.started_at);
            let event_wait_ms = if ack.raw_event_wait_ms.is_finite()
                && ack.raw_event_wait_ms >= 0.0
                && ack.raw_event_wait_ms <= elapsed_ms
            {
                ack.raw_event_wait_ms
            } else {
                0.0
            };

            if ack.ok {
                self.note_step_late(now, ack.late_from, ack.character_id, event_wait_ms);
                self.clear_fault(&format_id_key(ack.character_id));
                if !ack.party_id.is_empty() {
                    let party_key = format!("party:{}", ack.party_id);
                    self.clear_fault(&party_key);
                }
                if ack.party_id.is_empty() || sampled_parties.insert(ack.party_id.clone()) {
                    self.measure_step_lead(elapsed_ms - event_wait_ms);
                }
            }

            if ack.has_committed {
                let mut has_plan_step = false;
                let mut has_buff_step = false;
                let mut has_training_step = false;
                for s in &ack.review_steps {
                    match s.as_str() {
                        "plan" => has_plan_step = true,
                        "buff" => has_buff_step = true,
                        "training" => has_training_step = true,
                        _ => {}
                    }
                }
                let review_plan = has_plan_step && ack.has_economy_plan;
                let review_buff = has_buff_step && ack.has_buff_offer;
                let review_training = has_training_step;
                let mut forget_sent_plan = ack.has_economy_plan && !review_plan;
                let mut start_review = false;
                let mut refuse_checkpoint = false;
                let mut reviews_skipped = false;

                if review_plan || review_buff || review_training {
                    let valid_id = ack.character_id.is_finite()
                        && ack.character_id > 0.0
                        && ack.character_id.fract() == 0.0
                        && ack.character_id <= 9_007_199_254_740_991.0;
                    if !valid_id
                        || self.stopping
                        || ack.already_commanding
                        || occupied_slots >= self.max_in_flight
                    {
                        reviews_skipped_delta = reviews_skipped_delta.saturating_add(1);
                        reviews_skipped = true;
                        if review_plan {
                            forget_sent_plan = true;
                        }
                    } else if !ack.checkpoint_ok {
                        refuse_checkpoint = self.refuse_checkpoint(ack.character_id);
                        reviews_skipped_delta = reviews_skipped_delta.saturating_add(1);
                        reviews_skipped = true;
                        if review_plan {
                            forget_sent_plan = true;
                        }
                    } else {
                        occupied_slots = occupied_slots.saturating_add(1);
                        start_review = true;
                    }
                }

                actions.push(CommitAckAction {
                    idx: idx as u32,
                    mode: "committed".to_string(),
                    forget_sent_plan,
                    start_review,
                    review_plan,
                    review_buff,
                    review_training,
                    refuse_checkpoint,
                    reviews_skipped,
                });
            } else if ack.ok {
                ack_unbuilt_delta = ack_unbuilt_delta.saturating_add(1);
                actions.push(CommitAckAction {
                    idx: idx as u32,
                    mode: "unbuilt".to_string(),
                    forget_sent_plan: false,
                    start_review: false,
                    review_plan: false,
                    review_buff: false,
                    review_training: false,
                    refuse_checkpoint: false,
                    reviews_skipped: false,
                });
            } else {
                steps_refused_delta = steps_refused_delta.saturating_add(1);
                if dev_diag && ack.is_stale_refusal {
                    stale_delta = stale_delta.saturating_add(1);
                }
                actions.push(CommitAckAction {
                    idx: idx as u32,
                    mode: "refused".to_string(),
                    forget_sent_plan: ack.has_economy_plan,
                    start_review: false,
                    review_plan: false,
                    review_buff: false,
                    review_training: false,
                    refuse_checkpoint: false,
                    reviews_skipped: false,
                });
            }
        }
        CommitAckBatchOut {
            actions,
            stale_delta,
            steps_refused_delta,
            ack_unbuilt_delta,
            reviews_skipped_delta,
        }
    }
}

#[inline]
fn clamp_u32(val: f64, lo: u32, hi: u32, fallback: u32) -> u32 {
    if !val.is_finite() || val == 0.0 {
        return fallback.clamp(lo, hi);
    }
    let v = if val < lo as f64 {
        lo
    } else if val > hi as f64 {
        hi
    } else {
        val as u32
    };
    v.clamp(lo, hi)
}

// ============================================================================
// 3. Pure Coarse-Grained Policy & Transition Functions
// ============================================================================

#[derive(Clone, Debug)]
pub struct DuePartyMemberIn {
    pub activity: String,
    pub party_id: String,
    pub trade_meeting: bool,
    pub travel_arrival_at: f64,
    pub rest_until: f64,
    pub next_resolve_at: f64,
    pub updated_at: f64,
}

#[derive(Clone, Debug)]
pub struct DuePartyIn {
    pub party_id: String,
    pub next_resolve_at: f64,
    pub raid_defeated: bool,
    pub member_ids: Vec<f64>,
    pub members: Vec<DuePartyMemberIn>,
}

#[derive(Clone, Debug)]
pub struct ComputeDueAtIn {
    pub activity: String,
    pub updated_at: f64,
    pub next_resolve_at: f64,
    pub trade_meeting: bool,
    pub travel_arrival_at: f64,
    pub rest_until: f64,
    pub timestamp: f64,
    pub party_min_size: f64,
    pub leader_party: Option<DuePartyIn>,
}

pub fn party_integrity_invalid(
    party_id: &str,
    declared_member_ids: &[f64],
    member_party_ids: &[String],
    party_min_size: f64,
) -> bool {
    let min_size = if party_min_size.is_finite() && party_min_size > 2.0 {
        party_min_size as usize
    } else {
        2
    };
    let mut seen: HashSet<u64> = HashSet::new();
    let mut declared_count = 0usize;
    for &raw in declared_member_ids {
        if raw.is_finite() && raw != 0.0 && seen.insert(f64_key(raw)) {
            declared_count += 1;
        }
    }
    if declared_count < min_size {
        return true;
    }
    let attached_count = member_party_ids
        .iter()
        .filter(|pid| pid.as_str() == party_id)
        .count();
    attached_count < min_size || attached_count != declared_count
}

fn solo_next_due_at(
    activity: &str,
    updated_at: f64,
    next_resolve_at: f64,
    trade_meeting: bool,
    travel_arrival_at: f64,
    rest_until: f64,
    timestamp: f64,
) -> f64 {
    let state_due = norm_num_or_zero(next_resolve_at);
    if trade_meeting {
        let transition_due = match activity {
            "traveling" => norm_num_or_zero(travel_arrival_at),
            "resting" => norm_num_or_zero(rest_until),
            _ => 0.0,
        };
        return if transition_due > 0.0 {
            transition_due
        } else if state_due > 0.0 {
            state_due
        } else {
            timestamp
        };
    }
    if state_due > 0.0 {
        state_due
    } else {
        let fallback = if updated_at.is_nan() || updated_at == 0.0 {
            timestamp
        } else {
            updated_at
        };
        js_max(0.0, fallback)
    }
}

pub fn compute_due_at(input: &ComputeDueAtIn) -> f64 {
    if let Some(ref party) = input.leader_party {
        let meeting_pending = input.trade_meeting || party.members.iter().any(|m| m.trade_meeting);
        if meeting_pending {
            if party.raid_defeated {
                return input.timestamp;
            }
            let mut transition_due = f64::INFINITY;
            for member in &party.members {
                if !(member.trade_meeting
                    || member.activity == "resting"
                    || member.activity == "dead")
                {
                    continue;
                }
                if !matches!(
                    member.activity.as_str(),
                    "traveling" | "resting" | "dead" | "fighting"
                ) {
                    continue;
                }
                let due = solo_next_due_at(
                    &member.activity,
                    member.updated_at,
                    member.next_resolve_at,
                    member.trade_meeting,
                    member.travel_arrival_at,
                    member.rest_until,
                    input.timestamp,
                );
                if due > 0.0 {
                    transition_due = js_min(transition_due, due);
                }
            }
            if transition_due.is_finite() {
                return transition_due;
            }
        }
    }

    let state_due = norm_num_or_zero(input.next_resolve_at);
    if input.trade_meeting {
        return solo_next_due_at(
            &input.activity,
            input.updated_at,
            input.next_resolve_at,
            true,
            input.travel_arrival_at,
            input.rest_until,
            input.timestamp,
        );
    }
    let Some(ref party) = input.leader_party else {
        return solo_next_due_at(
            &input.activity,
            input.updated_at,
            input.next_resolve_at,
            false,
            input.travel_arrival_at,
            input.rest_until,
            input.timestamp,
        );
    };
    let party_due = norm_num_or_zero(party.next_resolve_at);
    let due = if party_due > 0.0 { party_due } else { state_due };
    let member_party_ids: Vec<String> = party.members.iter().map(|m| m.party_id.clone()).collect();
    if party_integrity_invalid(
        &party.party_id,
        &party.member_ids,
        &member_party_ids,
        input.party_min_size,
    ) {
        return input.timestamp;
    }
    if due > 0.0 {
        due
    } else {
        let fallback = if input.updated_at.is_nan() || input.updated_at == 0.0 {
            input.timestamp
        } else {
            input.updated_at
        };
        js_max(0.0, fallback)
    }
}

#[derive(Clone, Debug)]
pub struct PartyMemberSlotIn {
    pub character_id: f64,
    pub present: bool,
    pub party_id: String,
    pub has_pvp_encounter: bool,
    pub in_flight: bool,
}

#[derive(Clone, Debug)]
pub struct PartyCandidateIn {
    pub leader_id: f64,
    pub party_id: String,
    pub party_present: bool,
    pub party_hold_until: f64,
    pub timestamp: f64,
    pub declared_member_ids: Vec<f64>,
    pub members: Vec<PartyMemberSlotIn>,
    pub reserved: bool,
    pub party_min_size: u32,
    pub max_atomic_party_size: u32,
    pub full_roster_valid: bool,
    pub full_roster_len: u32,
    pub max_in_flight: u32,
    pub max_batch: u32,
    pub protocol_max_batch: u32,
    pub occupied_ownership: u32,
    pub remaining_limit: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PartyCandidateOut {
    pub action: String,
    pub requeue_at: f64,
    pub invalid_reason: Option<String>,
    pub candidate_member_ids: Vec<f64>,
    pub atomic_capacity_burst: bool,
    pub party_capacity_blocked: bool,
    pub capacity_deferral: bool,
}

pub fn eval_party_candidate(input: &PartyCandidateIn) -> PartyCandidateOut {
    if input.party_hold_until > input.timestamp {
        return PartyCandidateOut {
            action: "requeue_at".to_string(),
            requeue_at: input.party_hold_until,
            invalid_reason: None,
            candidate_member_ids: Vec::new(),
            atomic_capacity_burst: false,
            party_capacity_blocked: false,
            capacity_deferral: false,
        };
    }

    let raw_ids = if input.declared_member_ids.is_empty() {
        vec![input.leader_id]
    } else {
        input.declared_member_ids.clone()
    };
    let mut seen: HashSet<u64> = HashSet::new();
    let mut member_ids: Vec<f64> = Vec::new();
    for raw in raw_ids {
        if raw.is_finite() && raw != 0.0 && seen.insert(f64_key(raw)) {
            member_ids.push(raw);
        }
    }

    let mut slot_by_id: HashMap<u64, &PartyMemberSlotIn> = HashMap::with_capacity(input.members.len());
    for m in &input.members {
        slot_by_id.insert(f64_key(m.character_id), m);
    }

    for &mid in &member_ids {
        let present = slot_by_id
            .get(&f64_key(mid))
            .map(|s| s.present)
            .unwrap_or(false);
        if !present {
            return PartyCandidateOut {
                action: "requeue_delay_1000".to_string(),
                requeue_at: 0.0,
                invalid_reason: None,
                candidate_member_ids: Vec::new(),
                atomic_capacity_burst: false,
                party_capacity_blocked: false,
                capacity_deferral: false,
            };
        }
    }

    if member_ids.iter().any(|&mid| {
        slot_by_id
            .get(&f64_key(mid))
            .map(|s| s.has_pvp_encounter)
            .unwrap_or(false)
    }) {
        return PartyCandidateOut {
            action: "requeue_due".to_string(),
            requeue_at: 0.0,
            invalid_reason: None,
            candidate_member_ids: Vec::new(),
            atomic_capacity_burst: false,
            party_capacity_blocked: false,
            capacity_deferral: false,
        };
    }

    let attached_ids: Vec<f64> = member_ids
        .iter()
        .copied()
        .filter(|&mid| {
            slot_by_id
                .get(&f64_key(mid))
                .map(|s| s.party_id == input.party_id)
                .unwrap_or(false)
        })
        .collect();

    let minimum = if input.reserved {
        1usize
    } else {
        input.party_min_size as usize
    };
    let invalid_party_size = member_ids.len() < minimum;
    let membership_mismatch = attached_ids.len() != member_ids.len();
    let invalid_reason = if invalid_party_size {
        Some("party_min_size".to_string())
    } else if attached_ids.len() < minimum || membership_mismatch {
        Some("party_membership_mismatch".to_string())
    } else {
        None
    };

    let candidate_member_ids: Vec<f64> = if invalid_reason.is_some() {
        if !attached_ids.is_empty() {
            attached_ids
        } else {
            member_ids
                .iter()
                .copied()
                .filter(|&mid| f64_key(mid) == f64_key(input.leader_id))
                .collect()
        }
    } else {
        member_ids
    };

    let atomic_party_limit = if input.full_roster_valid {
        input.max_atomic_party_size.max(input.full_roster_len)
    } else {
        input.max_atomic_party_size
    };
    let cand_len = candidate_member_ids.len() as u32;
    let atomic_capacity_burst = cand_len > input.max_in_flight.min(input.max_batch)
        && cand_len <= atomic_party_limit
        && cand_len <= input.protocol_max_batch
        && input.occupied_ownership == 0;

    if cand_len > input.max_in_flight && !atomic_capacity_burst {
        return PartyCandidateOut {
            action: if cand_len <= atomic_party_limit {
                "schedule_due_break".to_string()
            } else {
                "schedule_250_continue".to_string()
            },
            requeue_at: 0.0,
            invalid_reason,
            candidate_member_ids,
            atomic_capacity_burst: false,
            party_capacity_blocked: true,
            capacity_deferral: true,
        };
    }

    if !input.party_present
        || candidate_member_ids.is_empty()
        || candidate_member_ids.iter().any(|&mid| {
            slot_by_id
                .get(&f64_key(mid))
                .map(|s| s.in_flight)
                .unwrap_or(false)
        })
    {
        return PartyCandidateOut {
            action: "requeue_delay_1000".to_string(),
            requeue_at: 0.0,
            invalid_reason,
            candidate_member_ids,
            atomic_capacity_burst: false,
            party_capacity_blocked: false,
            capacity_deferral: false,
        };
    }

    if cand_len > input.remaining_limit && !atomic_capacity_burst {
        return PartyCandidateOut {
            action: "schedule_due_break".to_string(),
            requeue_at: 0.0,
            invalid_reason,
            candidate_member_ids,
            atomic_capacity_burst: false,
            party_capacity_blocked: true,
            capacity_deferral: false,
        };
    }

    PartyCandidateOut {
        action: "admit".to_string(),
        requeue_at: 0.0,
        invalid_reason,
        candidate_member_ids,
        atomic_capacity_burst,
        party_capacity_blocked: false,
        capacity_deferral: false,
    }
}

#[derive(Clone, Debug)]
pub struct PartyTransitionIn {
    pub party_id: String,
    pub requested_leader_id: f64,
    pub member_ids: Vec<f64>,
    pub timestamp: f64,
    pub enqueued_at: f64,
    pub prev_party_updated_at: f64,
    pub activity: String,
    pub fence: bool,
    pub has_war_operation: bool,
    pub is_craft_material_objective: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PartyTransitionOut {
    pub resolution_member_id: f64,
    pub atomic_group_id: String,
    pub atomic_group_member_ids: Vec<f64>,
    pub should_fence_party: bool,
    pub next_party_updated_at: f64,
}

pub fn party_transition_plan(input: &PartyTransitionIn) -> PartyTransitionOut {
    let leader_id = norm_num_or_zero(input.requested_leader_id);
    let has_leader = input
        .member_ids
        .iter()
        .any(|&id| f64_key(norm_num_or_zero(id)) == f64_key(leader_id));
    let resolution_member_id = if has_leader {
        leader_id
    } else {
        input
            .member_ids
            .first()
            .copied()
            .map(norm_num_or_zero)
            .unwrap_or(0.0)
    };
    let atomic_group_member_ids: Vec<f64> = input
        .member_ids
        .iter()
        .copied()
        .filter(|&id| id.is_finite() && id != 0.0)
        .collect();
    let should_fence_party = input.fence
        || input.has_war_operation
        || (input.is_craft_material_objective
            && matches!(
                input.activity.as_str(),
                "party_travel" | "party_travel_wait" | "party_arrival"
            ));
    let next_party_updated_at = js_max(
        input.enqueued_at,
        norm_num_or_zero(input.prev_party_updated_at) + 1.0,
    );
    PartyTransitionOut {
        resolution_member_id,
        atomic_group_id: format!(
            "party:{}:{}:{}",
            input.party_id, input.timestamp, input.activity
        ),
        atomic_group_member_ids,
        should_fence_party,
        next_party_updated_at,
    }
}

#[derive(Clone, Debug)]
pub struct PartyTravelPhaseIn {
    pub meeting_pending: bool,
    pub party_travel_reason: Option<String>,
    pub party_travel_arrival_at: f64,
    pub member_replan_arrivals: Vec<f64>,
    pub started_at: f64,
    pub route_needed: bool,
    pub route_travel_ms: f64,
    pub fight_holds_trip: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PartyTravelPhaseOut {
    pub action: String,
    pub arrival_at: f64,
}

pub fn eval_party_travel_phase(input: &PartyTravelPhaseIn) -> PartyTravelPhaseOut {
    if !input.meeting_pending && input.party_travel_reason.as_deref() == Some("party_spot_replan")
    {
        let mut arrival_at = norm_num_or_zero(input.party_travel_arrival_at);
        for &m_arr in &input.member_replan_arrivals {
            arrival_at = js_max(arrival_at, norm_num_or_zero(m_arr));
        }
        return PartyTravelPhaseOut {
            action: if arrival_at > input.started_at {
                "travel_wait".to_string()
            } else {
                "travel_arrive".to_string()
            },
            arrival_at,
        };
    }
    if input.route_needed && !input.fight_holds_trip {
        let ms = norm_num_or_zero(input.route_travel_ms);
        let travel_ms = if ms > 0.0 { ms } else { HUNTING_TRAVEL_MS };
        return PartyTravelPhaseOut {
            action: "start_route_travel".to_string(),
            arrival_at: input.started_at + js_max(1_000.0, travel_ms),
        };
    }
    PartyTravelPhaseOut {
        action: "none".to_string(),
        arrival_at: 0.0,
    }
}

#[derive(Clone, Debug)]
pub struct PriorityForResultIn {
    pub state_activity: String,
    pub patch_activity: Option<String>,
    pub event_types: Vec<String>,
    pub trade_meeting: bool,
    pub non_adena_nonzero_item: bool,
}

pub fn priority_for_result(input: &PriorityForResultIn) -> &'static str {
    let activity = input
        .patch_activity
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(&input.state_activity);
    if activity == "dead"
        || input.state_activity == "dead"
        || input
            .event_types
            .iter()
            .any(|t| matches!(t.as_str(), "death" | "respawn" | "resurrection"))
    {
        return "P0";
    }
    if input.trade_meeting || input.non_adena_nonzero_item {
        return "P1";
    }
    "P2"
}

#[derive(Clone, Debug)]
pub struct CommandCompletionIn {
    pub ok: bool,
    pub payload_waiting: bool,
    pub is_review: bool,
    pub has_economy_plan: bool,
    pub ride_matches_command: bool,
    pub has_output: bool,
    pub output_valid: bool,
    pub output_revision: f64,
    pub output_updated_at: f64,
    pub latest_revision: f64,
    pub latest_updated_at: f64,
    pub same_latest_attempt: bool,
    pub same_output_latest: bool,
    pub retry_after_ms: f64,
    pub has_schedule_token: bool,
    pub scheduled_due_at: f64,
    pub retry_at: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CommandCompletionOut {
    pub waiting: bool,
    pub card_commit_mode: String,
    pub forget_sent_plan: bool,
    pub clear_fault: bool,
    pub answer_wake: bool,
    pub own_output: Option<String>,
    pub keep_current_output: bool,
    pub should_unschedule: bool,
    pub should_requeue: bool,
    pub requeue_due_at: f64,
}

pub fn eval_command_completion(input: &CommandCompletionIn) -> CommandCompletionOut {
    let waiting = input.ok && input.payload_waiting;
    let card_commit_mode = if input.ride_matches_command {
        if waiting {
            "wait".to_string()
        } else {
            "clear".to_string()
        }
    } else {
        "keep".to_string()
    };
    let forget_sent_plan = input.is_review && !input.ok && input.has_economy_plan;
    let own_output = if input.is_review && input.has_economy_plan && input.ok {
        Some("review".to_string())
    } else {
        None
    };

    if input.has_output {
        let keep_current_output = !input.output_valid
            || input.output_revision < input.latest_revision
            || (input.output_revision == input.latest_revision
                && input.output_updated_at < input.latest_updated_at)
            || (!input.same_latest_attempt
                && !input.same_output_latest
                && input.output_revision == input.latest_revision
                && input.output_updated_at <= input.latest_updated_at);
        let should_requeue = !waiting
            && (!input.ok || norm_num_or_zero(input.retry_after_ms) > 0.0)
            && input.has_schedule_token;
        let requeue_due_at = if should_requeue {
            js_max(input.scheduled_due_at, input.retry_at)
        } else {
            0.0
        };
        return CommandCompletionOut {
            waiting,
            card_commit_mode,
            forget_sent_plan,
            clear_fault: input.ok,
            answer_wake: input.ok,
            own_output,
            keep_current_output,
            should_unschedule: waiting,
            should_requeue,
            requeue_due_at,
        };
    }

    CommandCompletionOut {
        waiting,
        card_commit_mode,
        forget_sent_plan,
        clear_fault: input.ok,
        answer_wake: input.ok,
        own_output,
        keep_current_output: false,
        should_unschedule: false,
        should_requeue: !waiting,
        requeue_due_at: if !waiting { input.retry_at } else { 0.0 },
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PartyResolvePlanOut {
    pub recruit_mode: String, // "none" | "unavailable" | "check"
    pub delete_pending_recruits: bool,
    pub atomic_party: bool,
    pub needs_memory_group: bool,
    pub memory_group_id: String,
    pub next_party_updated_at: f64,
    pub raid_expected_revision: f64,
    pub raid_next_revision: f64,
    pub raid_status: String,
    pub replan_clear: bool,
    pub replan_active: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn eval_party_resolve_plan(
    has_pending_recruits: bool,
    any_recruit_busy: bool,
    meeting_pending: bool,
    dissolved: bool,
    raid: bool,
    paid_help: bool,
    material_hunt: bool,
    resolution_atomic: bool,
    any_member_memory_events: bool,
    leader_id: f64,
    run_started_at: f64,
    resolve_started_at: f64,
    prev_party_updated_at: f64,
    raid_world_available: bool,
    raid_authority_revision: f64,
    native_expedition: bool,
    has_requirement_progress: bool,
    all_members_in_progress: bool,
) -> PartyResolvePlanOut {
    let (recruit_mode, delete_pending_recruits) =
        if has_pending_recruits && !meeting_pending && !dissolved {
            if any_recruit_busy {
                ("unavailable".to_string(), false)
            } else {
                ("check".to_string(), true)
            }
        } else {
            ("none".to_string(), false)
        };

    let atomic_party = raid || paid_help || material_hunt || dissolved;
    let needs_memory_group = atomic_party || resolution_atomic || any_member_memory_events;
    let next_party_updated_at = if atomic_party {
        js_max(resolve_started_at, norm_num_or_zero(prev_party_updated_at) + 1.0)
    } else {
        norm_num_or_zero(prev_party_updated_at)
    };
    let rev = norm_num_or_zero(raid_authority_revision);
    let replan_clear =
        native_expedition || (has_requirement_progress && all_members_in_progress);
    let replan_active = has_requirement_progress && !replan_clear;

    PartyResolvePlanOut {
        recruit_mode,
        delete_pending_recruits,
        atomic_party,
        needs_memory_group,
        memory_group_id: format!(
            "hunt:{}:{}",
            norm_num_or_zero(leader_id),
            norm_num_or_zero(run_started_at)
        ),
        next_party_updated_at,
        raid_expected_revision: rev,
        raid_next_revision: rev + 1.0,
        raid_status: if raid_world_available {
            "active".to_string()
        } else {
            "unavailable".to_string()
        },
        replan_clear,
        replan_active,
    }
}

#[derive(Clone, Debug)]
pub struct SnapshotDueEntryIn {
    pub due_at: f64,
    pub in_flight: bool,
    pub commanding: bool,
    pub scheduled: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SnapshotDueOut {
    pub due: u32,
    pub due_age_ms: f64,
    pub scheduled: u32,
    pub in_flight: u32,
    pub commanding: u32,
    pub orphaned: u32,
}

pub fn eval_snapshot_due(entries: &[SnapshotDueEntryIn], now: f64) -> SnapshotDueOut {
    let mut due = 0u32;
    let mut oldest_due_at = now;
    let mut scheduled = 0u32;
    let mut in_flight = 0u32;
    let mut commanding = 0u32;
    let mut orphaned = 0u32;
    for entry in entries {
        if entry.due_at > now {
            continue;
        }
        due += 1;
        oldest_due_at = js_min(oldest_due_at, entry.due_at);
        if entry.in_flight {
            in_flight += 1;
        } else if entry.commanding {
            commanding += 1;
        } else if entry.scheduled {
            scheduled += 1;
        } else {
            orphaned += 1;
        }
    }
    SnapshotDueOut {
        due,
        due_age_ms: if due > 0 { js_max(0.0, now - oldest_due_at) } else { 0.0 },
        scheduled,
        in_flight,
        commanding,
        orphaned,
    }
}

#[derive(Clone, Debug)]
pub struct StalledEntryIn {
    pub character_id: f64,
    pub started_at: f64,
    pub party_id: String,
    pub has_pending_commit: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StalledRecoveryItem {
    pub member_ids: Vec<f64>,
    pub party_id: Option<String>,
    pub requeue_bot_id: Option<f64>,
}

pub fn eval_stalled_steps(entries: &[StalledEntryIn], timestamp: f64) -> Vec<StalledRecoveryItem> {
    const STEP_STALL_MS: f64 = 30_000.0;
    let mut out = Vec::new();
    let mut seen_parties: HashSet<String> = HashSet::new();
    let mut seen_bots: HashSet<u64> = HashSet::new();

    for entry in entries {
        if entry.has_pending_commit {
            continue;
        }
        if entry.started_at + STEP_STALL_MS > timestamp {
            break;
        }
        if !entry.party_id.is_empty() {
            if seen_parties.contains(&entry.party_id) {
                continue;
            }
            let party_members: Vec<&StalledEntryIn> = entries
                .iter()
                .filter(|e| e.party_id == entry.party_id)
                .collect();
            if party_members.iter().any(|e| e.has_pending_commit) {
                continue;
            }
            seen_parties.insert(entry.party_id.clone());
            let mut member_ids = Vec::with_capacity(party_members.len());
            for m in party_members {
                seen_bots.insert(f64_key(m.character_id));
                member_ids.push(m.character_id);
            }
            out.push(StalledRecoveryItem {
                member_ids,
                party_id: Some(entry.party_id.clone()),
                requeue_bot_id: None,
            });
        } else {
            let key = f64_key(entry.character_id);
            if !seen_bots.insert(key) {
                continue;
            }
            out.push(StalledRecoveryItem {
                member_ids: vec![entry.character_id],
                party_id: None,
                requeue_bot_id: Some(entry.character_id),
            });
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmptyTickClassification {
    pub empty_reason: String,
    pub gap_bucket: Option<String>,
}

pub fn classify_empty_tick(
    due_picked: u32,
    heap_size: u32,
    next_start_at: f64,
    timestamp: f64,
) -> EmptyTickClassification {
    if due_picked > 0 {
        return EmptyTickClassification {
            empty_reason: "no_step".to_string(),
            gap_bucket: None,
        };
    }
    if heap_size == 0 {
        return EmptyTickClassification {
            empty_reason: "heap_empty".to_string(),
            gap_bucket: None,
        };
    }
    let gap = next_start_at - timestamp;
    if !(gap > 0.0) {
        return EmptyTickClassification {
            empty_reason: "no_step".to_string(),
            gap_bucket: None,
        };
    }
    let bucket = if gap < 20.0 {
        "lt20ms"
    } else if gap < 100.0 {
        "lt100ms"
    } else if gap < 1_000.0 {
        "lt1s"
    } else {
        "ge1s"
    };
    EmptyTickClassification {
        empty_reason: "not_due".to_string(),
        gap_bucket: Some(bucket.to_string()),
    }
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn due_heap_ordering_and_derived_heads_match_brute_force() {
        let mut heap = DueHeapCore::new();
        let mut live: Vec<(u32, f64, f64, bool, bool, bool)> = Vec::new();
        let mut seed: u32 = 7;
        let mut roll = |n: u32| -> u32 {
            seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
            seed % n
        };
        for round in 0..600u32 {
            if !live.is_empty() && roll(3) == 0 {
                let idx = roll(live.len() as u32) as usize;
                let (slot, ..) = live.remove(idx);
                assert!(heap.remove(slot));
            } else {
                let due = roll(500) as f64;
                let cid = (round + 1) as f64;
                let fp = roll(9) == 0;
                let mt = roll(7) == 0;
                let ld = roll(5) == 0;
                let slot = heap.push(due, cid, fp, mt, ld);
                live.push((slot, due, cid, fp, mt, ld));
            }
            let min_all = live
                .iter()
                .min_by(|a, b| f64_cmp_asc(a.1, b.1).then_with(|| f64_cmp_asc(a.2, b.2)))
                .map(|x| x.0);
            let min_p = live
                .iter()
                .filter(|x| x.3)
                .min_by(|a, b| f64_cmp_asc(a.1, b.1).then_with(|| f64_cmp_asc(a.2, b.2)))
                .map(|x| x.0);
            let min_m = live
                .iter()
                .filter(|x| x.4)
                .min_by(|a, b| f64_cmp_asc(a.1, b.1).then_with(|| f64_cmp_asc(a.2, b.2)))
                .map(|x| x.0);
            let min_l = live
                .iter()
                .filter(|x| x.5)
                .min_by(|a, b| f64_cmp_asc(a.1, b.1).then_with(|| f64_cmp_asc(a.2, b.2)))
                .map(|x| x.0);
            assert_eq!(heap.peek(), min_all);
            assert_eq!(heap.peek_player(), min_p);
            assert_eq!(heap.peek_meeting(), min_m);
            assert_eq!(heap.peek_lead(), min_l);
            assert_eq!(heap.len() as usize, live.len());
        }
        while let Some(popped) = heap.pop() {
            let pos = live.iter().position(|x| x.0 == popped).unwrap();
            live.remove(pos);
            assert_eq!(heap.len() as usize, live.len());
        }
        assert!(live.is_empty());
    }

    #[test]
    fn due_heap_scan_holds_non_lead_entries_and_restores() {
        let mut heap = DueHeapCore::new();
        let s_retry = heap.push(1000.0, 8.0, false, false, false);
        let s_lead = heap.push(1500.0, 7.0, false, false, true);
        let s_future = heap.push(2000.0, 9.0, false, false, true);

        assert_eq!(heap.next_start_at(1000.0), 500.0);

        heap.begin_due_scan();
        let cand = heap.next_due_candidate(600.0, 1000.0, true);
        assert_eq!(cand, Some(s_lead));
        let cand2 = heap.next_due_candidate(600.0, 1000.0, true);
        assert_eq!(cand2, None);
        heap.finish_due_scan();

        assert_eq!(heap.len(), 2);
        assert_eq!(heap.peek(), Some(s_retry));
        assert_eq!(heap.pop_due(2000.0, 10), vec![s_retry, s_future]);
        assert!(heap.is_empty());
    }

    #[test]
    fn due_heap_scan_handles_mid_scan_remove_of_held_slot() {
        let mut heap = DueHeapCore::new();
        let s1 = heap.push(1100.0, 1.0, false, false, false);
        let s2 = heap.push(1200.0, 2.0, false, false, true);
        heap.begin_due_scan();
        assert_eq!(heap.next_due_candidate(1000.0, 500.0, true), Some(s2));
        assert!(heap.remove(s1));
        heap.finish_due_scan();
        assert_eq!(heap.len(), 0);
    }

    #[test]
    fn due_heap_nan_safety() {
        let mut heap = DueHeapCore::new();
        let s1 = heap.push(f64::NAN, 1.0, false, false, false);
        let s2 = heap.push(10.0, 2.0, false, false, false);
        assert_eq!(heap.peek(), Some(s1));
        assert_eq!(heap.pop(), Some(s1));
        assert_eq!(heap.pop(), Some(s2));
    }

    #[test]
    fn fault_hold_backoff_and_quarantine_parity() {
        let mut eng = KernelEngineCore::new(64.0, 32.0, 2000.0, 5000.0, 2.0, 5.0);
        let t0 = 100_000.0;
        let expected_delays = [1_000.0, 5_000.0, 30_000.0, 120_000.0, 600_000.0, 600_000.0];
        for (i, &delay) in expected_delays.iter().enumerate() {
            let out = eng.record_fault(
                "31".to_string(),
                "synthetic_deterministic_error".to_string(),
                "solo_project".to_string(),
                t0,
            );
            assert_eq!(out.hold_until, t0 + delay);
            assert_eq!(out.should_log, i == 0);
            assert_eq!(out.quarantined_now, i == 4);
            assert_eq!(out.count, (i + 1) as u32);
        }
        assert_eq!(
            eng.fault_counts(),
            FaultCounts {
                fault_backoff: 0,
                fault_quarantined: 1
            }
        );
        assert!(eng.clear_fault("31"));
        assert_eq!(
            eng.fault_counts(),
            FaultCounts {
                fault_backoff: 0,
                fault_quarantined: 0
            }
        );
    }

    #[test]
    fn step_lead_and_lateness_buckets() {
        let mut eng = KernelEngineCore::new(64.0, 32.0, 2000.0, 5000.0, 2.0, 5.0);
        eng.measure_step_lead(1500.0);
        assert_eq!(eng.step_lead_ms, 375.0);
        eng.measure_step_lead(100.0);
        assert!((eng.step_lead_ms - (375.0 + (100.0 - 375.0) * 0.02)).abs() < 1e-9);
        eng.note_step_late(141_000.0, 100_000.0, 6.0, 40_000.0);
        let max = eng.take_step_late_max();
        assert_eq!(max.max_ms, 1_000.0);
        assert_eq!(max.character_id, 6.0);
        assert_eq!(max.event_wait_ms, 40_000.0);
        assert_eq!(eng.step_late()[step_lateness_bucket_of(1_000.0)], 1);
        assert_eq!(eng.take_step_late_max().max_ms, 0.0);
    }

    #[test]
    fn flush_due_and_plan_groups_parity() {
        let eng = KernelEngineCore::new(64.0, 32.0, 2000.0, 5000.0, 2.0, 5.0);
        let d = eng.decide_flush_due(10_000.0, 1, 7_000.0, 0, 0, false);
        assert!(d.should_flush);
        assert_eq!(d.reason, "target_age");
        assert!(!d.force);

        let items = vec![
            FlushItemIn {
                idx: 0,
                character_id: 1.0,
                priority_rank: 2,
                enqueued_at: 100.0,
                atomic_group_id: None,
                atomic_group_member_count: 0,
            },
            FlushItemIn {
                idx: 1,
                character_id: 2.0,
                priority_rank: 1,
                enqueued_at: 200.0,
                atomic_group_id: Some("g1".to_string()),
                atomic_group_member_count: 2,
            },
            FlushItemIn {
                idx: 2,
                character_id: 3.0,
                priority_rank: 1,
                enqueued_at: 250.0,
                atomic_group_id: Some("g1".to_string()),
                atomic_group_member_count: 2,
            },
        ];
        let groups = eng.plan_flush_groups(&items, 1000.0, -1, false);
        assert_eq!(
            groups,
            vec![
                FlushGroupPlan {
                    member_indices: vec![1, 2],
                    atomic_group_member_count: 2
                },
                FlushGroupPlan {
                    member_indices: vec![0],
                    atomic_group_member_count: 0
                }
            ]
        );
    }

    #[test]
    fn eval_party_candidate_handles_burst_and_mismatch() {
        let cand = eval_party_candidate(&PartyCandidateIn {
            leader_id: 1.0,
            party_id: "p1".to_string(),
            party_present: true,
            party_hold_until: 0.0,
            timestamp: 10_000.0,
            declared_member_ids: vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
            members: (1..=6)
                .map(|id| PartyMemberSlotIn {
                    character_id: id as f64,
                    present: true,
                    party_id: "p1".to_string(),
                    has_pvp_encounter: false,
                    in_flight: false,
                })
                .collect(),
            reserved: false,
            party_min_size: 2,
            max_atomic_party_size: 5,
            full_roster_valid: true,
            full_roster_len: 9,
            max_in_flight: 4,
            max_batch: 64,
            protocol_max_batch: 64,
            occupied_ownership: 0,
            remaining_limit: 4,
        });
        assert_eq!(cand.action, "admit");
        assert!(cand.atomic_capacity_burst);
        assert_eq!(cand.invalid_reason, None);
        assert_eq!(cand.candidate_member_ids.len(), 6);
    }

    #[test]
    fn compute_due_at_and_priority_parity() {
        let due = compute_due_at(&ComputeDueAtIn {
            activity: "hunting".to_string(),
            updated_at: 5_000.0,
            next_resolve_at: 2_000.0,
            trade_meeting: false,
            travel_arrival_at: 0.0,
            rest_until: 0.0,
            timestamp: 10_000.0,
            party_min_size: 2.0,
            leader_party: Some(DuePartyIn {
                party_id: "p1".to_string(),
                next_resolve_at: 30_000.0,
                raid_defeated: false,
                member_ids: vec![10.0, 11.0],
                members: vec![DuePartyMemberIn {
                    activity: "hunting".to_string(),
                    party_id: "p1".to_string(),
                    trade_meeting: false,
                    travel_arrival_at: 0.0,
                    rest_until: 0.0,
                    next_resolve_at: 2_000.0,
                    updated_at: 5_000.0,
                }],
            }),
        });
        assert_eq!(due, 10_000.0);

        assert_eq!(
            priority_for_result(&PriorityForResultIn {
                state_activity: "traveling".to_string(),
                patch_activity: Some("dead".to_string()),
                event_types: vec![],
                trade_meeting: false,
                non_adena_nonzero_item: false,
            }),
            "P0"
        );
    }

    #[test]
    fn process_commit_acks_handles_reviews_budget_and_event_wait() {
        let mut eng = KernelEngineCore::new(64.0, 2.0, 2000.0, 5000.0, 2.0, 5.0);
        let out = eng.process_commit_acks(
            &[
                CommitAckIn {
                    character_id: 1.0,
                    ok: true,
                    has_committed: true,
                    started_at: 10_000.0,
                    late_from: 10_000.0,
                    raw_event_wait_ms: 500.0,
                    party_id: String::new(),
                    review_steps: vec!["plan".to_string()],
                    has_economy_plan: true,
                    has_buff_offer: false,
                    is_stale_refusal: false,
                    checkpoint_ok: true,
                    already_commanding: false,
                },
                CommitAckIn {
                    character_id: 2.0,
                    ok: true,
                    has_committed: true,
                    started_at: 10_000.0,
                    late_from: 10_000.0,
                    raw_event_wait_ms: 0.0,
                    party_id: String::new(),
                    review_steps: vec!["plan".to_string()],
                    has_economy_plan: true,
                    has_buff_offer: false,
                    is_stale_refusal: false,
                    checkpoint_ok: true,
                    already_commanding: false,
                },
            ],
            12_000.0,
            3, // 3 occupied -> after 1st ack frees 1 => 2 == max_in_flight => skipped!
            true,
        );
        assert_eq!(out.actions.len(), 2);
        assert!(!out.actions[0].start_review);
        assert!(out.actions[0].reviews_skipped);
        assert!(out.actions[0].forget_sent_plan);
        assert!(out.actions[1].start_review);
        assert_eq!(out.reviews_skipped_delta, 1);
    }

    #[test]
    fn command_completion_and_party_transition_parity() {
        let comp = eval_command_completion(&CommandCompletionIn {
            ok: false,
            payload_waiting: false,
            is_review: true,
            has_economy_plan: true,
            ride_matches_command: true,
            has_output: true,
            output_valid: true,
            output_revision: 4.0,
            output_updated_at: 100.0,
            latest_revision: 5.0,
            latest_updated_at: 100.0,
            same_latest_attempt: false,
            same_output_latest: false,
            retry_after_ms: 0.0,
            has_schedule_token: true,
            scheduled_due_at: 5000.0,
            retry_at: 7000.0,
        });
        assert!(comp.forget_sent_plan);
        assert!(comp.keep_current_output);
        assert!(comp.should_requeue);
        assert_eq!(comp.requeue_due_at, 7000.0);
        assert_eq!(comp.card_commit_mode, "clear");

        let plan = party_transition_plan(&PartyTransitionIn {
            party_id: "p1".to_string(),
            requested_leader_id: 99.0,
            member_ids: vec![10.0, 20.0],
            timestamp: 5000.0,
            enqueued_at: 5100.0,
            prev_party_updated_at: 5200.0,
            activity: "party_travel".to_string(),
            fence: false,
            has_war_operation: false,
            is_craft_material_objective: true,
        });
        assert_eq!(plan.resolution_member_id, 10.0);
        assert!(plan.should_fence_party);
        assert_eq!(plan.next_party_updated_at, 5201.0);

        let resolve_plan = eval_party_resolve_plan(
            true, false, false, false, true, false, false, false, false, 10.0, 1000.0, 1200.0,
            1100.0, false, 4.0, false, true, true,
        );
        assert_eq!(resolve_plan.recruit_mode, "check");
        assert!(resolve_plan.delete_pending_recruits);
        assert!(resolve_plan.atomic_party);
        assert!(resolve_plan.needs_memory_group);
        assert_eq!(resolve_plan.memory_group_id, "hunt:10:1000");
        assert_eq!(resolve_plan.next_party_updated_at, 1200.0);
        assert_eq!(resolve_plan.raid_expected_revision, 4.0);
        assert_eq!(resolve_plan.raid_next_revision, 5.0);
        assert_eq!(resolve_plan.raid_status, "unavailable");
        assert!(resolve_plan.replan_clear);
        assert!(!resolve_plan.replan_active);

        let snap_due = eval_snapshot_due(
            &[
                SnapshotDueEntryIn { due_at: 900.0, in_flight: false, commanding: false, scheduled: true },
                SnapshotDueEntryIn { due_at: 800.0, in_flight: false, commanding: false, scheduled: false },
                SnapshotDueEntryIn { due_at: 1200.0, in_flight: false, commanding: false, scheduled: true },
            ],
            1000.0,
        );
        assert_eq!(snap_due.due, 2);
        assert_eq!(snap_due.due_age_ms, 200.0);
        assert_eq!(snap_due.scheduled, 1);
        assert_eq!(snap_due.orphaned, 1);

        let stalled = eval_stalled_steps(
            &[
                StalledEntryIn {
                    character_id: 1.0,
                    started_at: 1000.0,
                    party_id: "p1".to_string(),
                    has_pending_commit: false,
                },
                StalledEntryIn {
                    character_id: 2.0,
                    started_at: 1000.0,
                    party_id: "p1".to_string(),
                    has_pending_commit: false,
                },
                StalledEntryIn {
                    character_id: 3.0,
                    started_at: 20_000.0,
                    party_id: String::new(),
                    has_pending_commit: false,
                },
            ],
            35_000.0,
        );
        assert_eq!(stalled.len(), 1);
        assert_eq!(stalled[0].member_ids, vec![1.0, 2.0]);
    }
}
