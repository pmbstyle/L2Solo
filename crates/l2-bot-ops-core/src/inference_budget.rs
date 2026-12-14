//! Pure-safe sliding-window LLM inference budget tracker and interactive waiter queue.
//!
//! Tracks per-bot and global request, prompt-token, and completion-token quotas over a
//! rolling 60s window, manages active-request concurrency leases, and handles FIFO
//! interactive waiter queuing/pumping with zero external dependencies.

use std::collections::{HashMap, VecDeque};

use crate::finite_or;

pub const WINDOW_MS: f64 = 60_000.0;
pub const RESERVATION_TTL_MS: f64 = WINDOW_MS;
pub const GLOBAL_WAITER_TTL_MS: f64 = 5.0 * 60.0 * 1000.0;
pub const MAX_GLOBAL_WAITERS: usize = 256;

pub const PER_BOT_MAX_REQUESTS: u32 = 6;
pub const PER_BOT_PROMPT_TOKENS: f64 = 12_000.0;
pub const PER_BOT_COMPLETION_TOKENS: f64 = 2_400.0;

pub const GLOBAL_MAX_REQUESTS: u32 = 240;
pub const GLOBAL_PROMPT_TOKENS: f64 = 300_000.0;
pub const GLOBAL_COMPLETION_TOKENS: f64 = 64_000.0;

pub const DEFAULT_MAX_CONCURRENT_REQUESTS: u32 = 32;
pub const DEFAULT_MAX_TOKENS: f64 = 320.0;

#[inline]
fn non_negative(value: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

#[inline]
fn ceil_non_negative(value: f64) -> f64 {
    let c = value.ceil();
    if c.is_finite() && c > 0.0 {
        c
    } else {
        0.0
    }
}

/// Slices a string by UTF-16 code units to match `String.prototype.slice(0, max_units)`.
fn slice_utf16(input: &str, fallback: &str, max_units: usize) -> String {
    let source = if input.is_empty() { fallback } else { input };
    let units: Vec<u16> = source.encode_utf16().take(max_units).collect();
    String::from_utf16_lossy(&units)
}

/// Computes an admission priority score for a queued waiter (higher = more urgent).
pub fn waiter_admission_score(priority: &str, bypass: bool, waited_ms: f64) -> f64 {
    let bypass_bonus = if bypass { 1000.0 } else { 0.0 };
    let priority_bonus = match priority {
        "interactive" => 500.0,
        "high" => 250.0,
        "background" => -100.0,
        _ => 0.0,
    };
    let age_bonus = non_negative(waited_ms) / 1000.0;
    bypass_bonus + priority_bonus + age_bonus
}

#[derive(Debug, Clone)]
pub struct GlobalConfig {
    pub max_in_flight: u32,
    pub max_requests: u32,
    pub prompt_budget: f64,
    pub completion_budget: f64,
    pub default_max_tokens: f64,
}

impl GlobalConfig {
    pub fn from_raw(max_concurrent_requests: Option<f64>, default_max_tokens: Option<f64>) -> Self {
        let raw_concurrent = finite_or(
            max_concurrent_requests.unwrap_or(DEFAULT_MAX_CONCURRENT_REQUESTS as f64),
            DEFAULT_MAX_CONCURRENT_REQUESTS as f64,
        )
        .floor();
        let max_in_flight = if raw_concurrent <= 1.0 {
            1
        } else if raw_concurrent >= u32::MAX as f64 {
            u32::MAX
        } else {
            raw_concurrent as u32
        };
        let default_tokens = non_negative(default_max_tokens.unwrap_or(DEFAULT_MAX_TOKENS));
        Self {
            max_in_flight,
            max_requests: GLOBAL_MAX_REQUESTS,
            prompt_budget: GLOBAL_PROMPT_TOKENS,
            completion_budget: GLOBAL_COMPLETION_TOKENS,
            default_max_tokens: default_tokens,
        }
    }
}

impl Default for GlobalConfig {
    fn default() -> Self {
        Self::from_raw(None, None)
    }
}

#[derive(Debug, Clone)]
pub struct ReserveInput {
    pub now: f64,
    pub pump_now: f64,
    pub bypass: bool,
    pub max_requests: Option<f64>,
    pub prompt_budget: Option<f64>,
    pub completion_budget: Option<f64>,
    pub estimated_prompt_tokens: Option<f64>,
    pub max_completion_tokens: Option<f64>,
    pub event: Option<String>,
    pub priority: Option<String>,
}

#[derive(Debug, Clone)]
pub struct UsageInput {
    pub prompt_tokens: Option<f64>,
    pub completion_tokens: Option<f64>,
    pub cost: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct ReservationSnapshot {
    pub id: String,
    pub seq_id: u64,
    pub bot_id: i64,
    pub started_at: f64,
    pub prompt_tokens: f64,
    pub completion_tokens: f64,
    pub reserved_prompt_tokens: f64,
    pub reserved_completion_tokens: f64,
    pub settled: bool,
    pub bypass: bool,
    pub event: String,
    pub priority: String,
}

#[derive(Debug, Clone)]
pub struct GlobalStatusSnapshot {
    pub enabled: bool,
    pub window_ms: f64,
    pub in_flight: u32,
    pub max_in_flight: u32,
    pub requests: u32,
    pub max_requests: u32,
    pub prompt_tokens: f64,
    pub prompt_budget: f64,
    pub completion_tokens: f64,
    pub completion_budget: f64,
    pub remaining_requests: u32,
    pub remaining_prompt_tokens: f64,
    pub remaining_completion_tokens: f64,
    pub next_reset_at: Option<f64>,
    pub last_denied_reason: Option<String>,
    pub last_denied_at: Option<f64>,
    pub queued_requests: u32,
}

#[derive(Debug, Clone)]
pub struct BotStatusSnapshot {
    pub enabled: bool,
    pub window_ms: f64,
    pub requests: u32,
    pub bypassed_requests: u32,
    pub max_requests: u32,
    pub prompt_tokens: f64,
    pub prompt_budget: f64,
    pub completion_tokens: f64,
    pub completion_budget: f64,
    pub cost: f64,
    pub remaining_requests: u32,
    pub remaining_prompt_tokens: f64,
    pub remaining_completion_tokens: f64,
    pub next_reset_at: Option<f64>,
    pub last_denied_reason: Option<String>,
    pub has_last_denied_at: bool,
    pub last_denied_at: Option<f64>,
    pub global: GlobalStatusSnapshot,
}

#[derive(Debug, Clone)]
pub struct ReserveOutcome {
    pub ok: bool,
    pub bypassed: bool,
    pub queued: bool,
    pub waiter_id: Option<u64>,
    pub reason: Option<String>,
    pub retry_after_ms: Option<f64>,
    pub reservation: Option<ReservationSnapshot>,
    pub status: Option<BotStatusSnapshot>,
}

#[derive(Debug, Clone)]
pub struct PumpedWaiter {
    pub waiter_id: u64,
    pub outcome: ReserveOutcome,
}

#[derive(Debug, Clone, Default)]
pub struct SideEffects {
    pub expired_seq_ids: Vec<u64>,
    pub cancelled_waiter_ids: Vec<u64>,
    pub pumped_waiters: Vec<PumpedWaiter>,
}

#[derive(Debug, Clone)]
pub struct SettleOutcome {
    pub settled: bool,
    pub prompt_tokens: f64,
    pub completion_tokens: f64,
    pub total_tokens: f64,
    pub cost: Option<f64>,
    pub effects: SideEffects,
}

#[derive(Debug, Clone)]
struct ReservationEntry {
    seq_id: u64,
    id: String,
    bot_id: i64,
    started_at: f64,
    prompt_tokens: f64,
    completion_tokens: f64,
    reserved_prompt_tokens: f64,
    reserved_completion_tokens: f64,
    cost: Option<f64>,
    settled: bool,
    expired: bool,
    active: bool,
    bypass: bool,
    event: String,
    priority: String,
    global_slot_released: bool,
    in_bot_bucket: bool,
    in_global_bucket: bool,
}

impl ReservationEntry {
    fn snapshot(&self) -> ReservationSnapshot {
        ReservationSnapshot {
            id: self.id.clone(),
            seq_id: self.seq_id,
            bot_id: self.bot_id,
            started_at: self.started_at,
            prompt_tokens: self.prompt_tokens,
            completion_tokens: self.completion_tokens,
            reserved_prompt_tokens: self.reserved_prompt_tokens,
            reserved_completion_tokens: self.reserved_completion_tokens,
            settled: self.settled,
            bypass: self.bypass,
            event: self.event.clone(),
            priority: self.priority.clone(),
        }
    }
}

#[derive(Debug, Default)]
struct BotBucket {
    entry_ids: Vec<u64>,
    last_denied_at: f64,
    last_denied_reason: Option<String>,
}

#[derive(Debug, Default)]
struct GlobalBucket {
    entry_ids: Vec<u64>,
    in_flight: u32,
    last_denied_at: f64,
    last_denied_reason: Option<String>,
}

#[derive(Debug, Clone)]
struct WaiterEntry {
    waiter_id: u64,
    bot_id: i64,
    enqueued_at: f64,
    input: ReserveInput,
}

#[derive(Debug, Default)]
pub struct InferenceBudgetEngine {
    buckets: HashMap<i64, BotBucket>,
    global_bucket: GlobalBucket,
    entries: HashMap<u64, ReservationEntry>,
    waiters: VecDeque<WaiterEntry>,
    next_seq_id: u64,
    reservation_sequence: u64,
    waiter_sequence: u64,
}

impl InferenceBudgetEngine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn bucket_count(&self) -> u32 {
        self.buckets.len().min(u32::MAX as usize) as u32
    }

    pub fn waiter_count(&self) -> usize {
        self.waiters.len()
    }

    pub fn is_expired(&self, seq_id: u64) -> bool {
        self.entries.get(&seq_id).map(|e| e.expired).unwrap_or(false)
    }

    /// Returns the highest admission score among currently queued waiters (or 0.0 if empty).
    pub fn max_queued_waiter_score(&self, now: f64) -> f64 {
        self.waiters
            .iter()
            .map(|w| {
                let priority = w.input.priority.as_deref().unwrap_or("normal");
                waiter_admission_score(priority, w.input.bypass, now - w.enqueued_at)
            })
            .fold(0.0, crate::js_max)
    }

    fn prune_bot(&mut self, bot_id: i64, now: f64) {
        let mut removed = Vec::new();
        if let Some(bucket) = self.buckets.get_mut(&bot_id) {
            bucket.entry_ids.retain(|&seq_id| {
                let keep = self
                    .entries
                    .get(&seq_id)
                    .map(|e| (e.active && !e.settled) || (now - e.started_at < WINDOW_MS))
                    .unwrap_or(false);
                if !keep {
                    removed.push(seq_id);
                }
                keep
            });
        }
        for seq_id in removed {
            let mut drop_entry = false;
            if let Some(entry) = self.entries.get_mut(&seq_id) {
                entry.in_bot_bucket = false;
                drop_entry = !entry.in_global_bucket;
            }
            if drop_entry {
                self.entries.remove(&seq_id);
            }
        }
    }

    fn prune_global(&mut self, now: f64, effects: &mut SideEffects) -> bool {
        let mut removed = Vec::new();
        self.global_bucket.entry_ids.retain(|&seq_id| {
            let keep = self
                .entries
                .get(&seq_id)
                .map(|e| (e.active && !e.settled) || (now - e.started_at < WINDOW_MS))
                .unwrap_or(false);
            if !keep {
                removed.push(seq_id);
            }
            keep
        });
        let mut expired_any = false;
        for seq_id in removed {
            let mut drop_entry = false;
            if let Some(entry) = self.entries.get_mut(&seq_id) {
                entry.in_global_bucket = false;
                if !entry.settled {
                    if !entry.global_slot_released {
                        entry.global_slot_released = true;
                        self.global_bucket.in_flight =
                            self.global_bucket.in_flight.saturating_sub(1);
                    }
                    entry.expired = true;
                    entry.settled = true;
                    effects.expired_seq_ids.push(seq_id);
                    expired_any = true;
                }
                drop_entry = !entry.in_bot_bucket;
            }
            if drop_entry {
                self.entries.remove(&seq_id);
            }
        }
        expired_any
    }

    fn bucket_metrics(&self, entry_ids: &[u64]) -> (u32, u32, f64, f64, u32, f64, f64, f64) {
        let mut total_count: u32 = 0;
        let mut bypassed_count: u32 = 0;
        let mut prompt_sum: f64 = 0.0;
        let mut completion_sum: f64 = 0.0;
        let mut quota_count: u32 = 0;
        let mut quota_prompt: f64 = 0.0;
        let mut quota_completion: f64 = 0.0;
        let mut known_cost: f64 = 0.0;

        for seq_id in entry_ids {
            if let Some(entry) = self.entries.get(seq_id) {
                total_count = total_count.saturating_add(1);
                let p = non_negative(entry.prompt_tokens);
                let c = non_negative(entry.completion_tokens);
                prompt_sum += p;
                completion_sum += c;
                if let Some(cost) = entry.cost {
                    if cost.is_finite() {
                        known_cost += cost;
                    }
                }
                if entry.bypass {
                    bypassed_count = bypassed_count.saturating_add(1);
                } else {
                    quota_count = quota_count.saturating_add(1);
                    quota_prompt += p;
                    quota_completion += c;
                }
            }
        }

        (
            total_count,
            bypassed_count,
            prompt_sum,
            completion_sum,
            quota_count,
            quota_prompt,
            quota_completion,
            known_cost,
        )
    }

    fn snapshot_global(&self, cfg: &GlobalConfig) -> GlobalStatusSnapshot {
        let (
            requests,
            _bypassed,
            prompt_tokens,
            completion_tokens,
            quota_requests,
            quota_prompt_tokens,
            quota_completion_tokens,
            _cost,
        ) = self.bucket_metrics(&self.global_bucket.entry_ids);

        let oldest_started_at = self
            .global_bucket
            .entry_ids
            .first()
            .and_then(|id| self.entries.get(id))
            .map(|e| e.started_at);

        let last_denied_at = if self.global_bucket.last_denied_at != 0.0
            && self.global_bucket.last_denied_at.is_finite()
        {
            Some(self.global_bucket.last_denied_at)
        } else {
            None
        };

        GlobalStatusSnapshot {
            enabled: true,
            window_ms: WINDOW_MS,
            in_flight: self.global_bucket.in_flight,
            max_in_flight: cfg.max_in_flight,
            requests,
            max_requests: cfg.max_requests,
            prompt_tokens,
            prompt_budget: cfg.prompt_budget,
            completion_tokens,
            completion_budget: cfg.completion_budget,
            remaining_requests: cfg.max_requests.saturating_sub(quota_requests),
            remaining_prompt_tokens: non_negative(cfg.prompt_budget - quota_prompt_tokens),
            remaining_completion_tokens: non_negative(
                cfg.completion_budget - quota_completion_tokens,
            ),
            next_reset_at: oldest_started_at.map(|s| s + WINDOW_MS),
            last_denied_reason: self.global_bucket.last_denied_reason.clone(),
            last_denied_at,
            queued_requests: self.waiters.len().min(u32::MAX as usize) as u32,
        }
    }

    fn snapshot_bot(
        &self,
        bot_id: Option<i64>,
        cfg: &GlobalConfig,
    ) -> BotStatusSnapshot {
        let global = self.snapshot_global(cfg);
        let Some(id) = bot_id.filter(|&v| v > 0) else {
            return BotStatusSnapshot {
                enabled: true,
                window_ms: WINDOW_MS,
                requests: 0,
                bypassed_requests: 0,
                max_requests: PER_BOT_MAX_REQUESTS,
                prompt_tokens: 0.0,
                prompt_budget: PER_BOT_PROMPT_TOKENS,
                completion_tokens: 0.0,
                completion_budget: PER_BOT_COMPLETION_TOKENS,
                cost: 0.0,
                remaining_requests: 0,
                remaining_prompt_tokens: 0.0,
                remaining_completion_tokens: 0.0,
                next_reset_at: None,
                last_denied_reason: None,
                has_last_denied_at: false,
                last_denied_at: None,
                global,
            };
        };

        let bucket = self.buckets.get(&id);
        let entry_ids: &[u64] = bucket.map(|b| b.entry_ids.as_slice()).unwrap_or(&[]);
        let (
            requests,
            bypassed_requests,
            prompt_tokens,
            completion_tokens,
            quota_requests,
            quota_prompt_tokens,
            quota_completion_tokens,
            cost,
        ) = self.bucket_metrics(entry_ids);

        let oldest_started_at = entry_ids
            .first()
            .and_then(|eid| self.entries.get(eid))
            .map(|e| e.started_at);

        let last_denied_reason = bucket.and_then(|b| b.last_denied_reason.clone());
        let last_denied_at = bucket.and_then(|b| {
            if b.last_denied_at != 0.0 && b.last_denied_at.is_finite() {
                Some(b.last_denied_at)
            } else {
                None
            }
        });

        BotStatusSnapshot {
            enabled: true,
            window_ms: WINDOW_MS,
            requests,
            bypassed_requests,
            max_requests: PER_BOT_MAX_REQUESTS,
            prompt_tokens,
            prompt_budget: PER_BOT_PROMPT_TOKENS,
            completion_tokens,
            completion_budget: PER_BOT_COMPLETION_TOKENS,
            cost,
            remaining_requests: PER_BOT_MAX_REQUESTS.saturating_sub(quota_requests),
            remaining_prompt_tokens: non_negative(PER_BOT_PROMPT_TOKENS - quota_prompt_tokens),
            remaining_completion_tokens: non_negative(
                PER_BOT_COMPLETION_TOKENS - quota_completion_tokens,
            ),
            next_reset_at: oldest_started_at.map(|s| s + WINDOW_MS),
            last_denied_reason,
            has_last_denied_at: true,
            last_denied_at,
            global,
        }
    }

    pub fn global_status(
        &mut self,
        now: f64,
        pump_now: f64,
        cfg: &GlobalConfig,
    ) -> (GlobalStatusSnapshot, SideEffects) {
        let mut effects = SideEffects::default();
        if self.prune_global(now, &mut effects) {
            self.pump_waiters(pump_now, cfg, &mut effects);
        }
        (self.snapshot_global(cfg), effects)
    }

    pub fn status(
        &mut self,
        bot_id: Option<i64>,
        now: f64,
        pump_now: f64,
        cfg: &GlobalConfig,
    ) -> (BotStatusSnapshot, SideEffects) {
        let mut effects = SideEffects::default();
        if let Some(id) = bot_id.filter(|&v| v > 0) {
            self.buckets.entry(id).or_default();
            self.prune_bot(id, now);
        }
        if self.prune_global(now, &mut effects) {
            self.pump_waiters(pump_now, cfg, &mut effects);
        }
        (self.snapshot_bot(bot_id, cfg), effects)
    }

    fn bot_rejection(
        &mut self,
        bot_id: i64,
        reason: &str,
        now: f64,
        retry_after_ms: f64,
    ) -> ReserveOutcome {
        if let Some(bucket) = self.buckets.get_mut(&bot_id) {
            bucket.last_denied_at = now;
            bucket.last_denied_reason = Some(reason.to_string());
        }
        ReserveOutcome {
            ok: false,
            bypassed: false,
            queued: false,
            waiter_id: None,
            reason: Some(reason.to_string()),
            retry_after_ms: Some(ceil_non_negative(retry_after_ms)),
            reservation: None,
            status: None,
        }
    }

    fn global_rejection(
        &mut self,
        reason: &str,
        now: f64,
        retry_after_ms: f64,
    ) -> ReserveOutcome {
        self.global_bucket.last_denied_at = now;
        self.global_bucket.last_denied_reason = Some(reason.to_string());
        ReserveOutcome {
            ok: false,
            bypassed: false,
            queued: false,
            waiter_id: None,
            reason: Some(reason.to_string()),
            retry_after_ms: Some(ceil_non_negative(retry_after_ms)),
            reservation: None,
            status: None,
        }
    }

    fn pump_waiters(&mut self, pump_now: f64, cfg: &GlobalConfig, effects: &mut SideEffects) {
        while !self.waiters.is_empty() && self.global_bucket.in_flight < cfg.max_in_flight {
            let Some(waiter) = self.waiters.pop_front() else {
                break;
            };
            let mut req = waiter.input;
            req.now = pump_now;
            req.pump_now = pump_now;
            let outcome = self.reserve_internal(
                Some(waiter.bot_id),
                req,
                cfg,
                true,
                false,
                effects,
            );
            effects.pumped_waiters.push(PumpedWaiter {
                waiter_id: waiter.waiter_id,
                outcome,
            });
        }
    }

    pub fn reserve(
        &mut self,
        bot_id: Option<i64>,
        input: ReserveInput,
        cfg: &GlobalConfig,
    ) -> (ReserveOutcome, SideEffects) {
        let mut effects = SideEffects::default();
        let outcome = self.reserve_internal(bot_id, input, cfg, false, true, &mut effects);
        (outcome, effects)
    }

    fn reserve_internal(
        &mut self,
        bot_id: Option<i64>,
        input: ReserveInput,
        cfg: &GlobalConfig,
        granting_queued: bool,
        allow_pump: bool,
        effects: &mut SideEffects,
    ) -> ReserveOutcome {
        let Some(id) = bot_id.filter(|&v| v > 0) else {
            return ReserveOutcome {
                ok: false,
                bypassed: false,
                queued: false,
                waiter_id: None,
                reason: Some("missing_bot".to_string()),
                retry_after_ms: None,
                reservation: None,
                status: None,
            };
        };

        let now = input.now;
        self.buckets.entry(id).or_default();
        self.prune_bot(id, now);

        let raw_max_requests = finite_or(
            input.max_requests.unwrap_or(PER_BOT_MAX_REQUESTS as f64),
            PER_BOT_MAX_REQUESTS as f64,
        )
        .floor();
        let max_requests = if raw_max_requests <= 1.0 {
            1
        } else if raw_max_requests >= u32::MAX as f64 {
            u32::MAX
        } else {
            raw_max_requests as u32
        };

        let prompt_budget = finite_or(
            input.prompt_budget.unwrap_or(PER_BOT_PROMPT_TOKENS),
            PER_BOT_PROMPT_TOKENS,
        )
        .max(240.0);
        let completion_budget = finite_or(
            input.completion_budget.unwrap_or(PER_BOT_COMPLETION_TOKENS),
            PER_BOT_COMPLETION_TOKENS,
        )
        .max(64.0);
        let prompt_tokens = non_negative(input.estimated_prompt_tokens.unwrap_or(0.0));
        let completion_tokens = non_negative(
            input
                .max_completion_tokens
                .unwrap_or(cfg.default_max_tokens),
        );

        if !input.bypass {
            let entry_ids = &self.buckets.get(&id).expect("bucket inserted").entry_ids;
            let (
                _total,
                _bypassed,
                _p_sum,
                _c_sum,
                quota_count,
                quota_prompt,
                quota_completion,
                _cost,
            ) = self.bucket_metrics(entry_ids);
            let retry_after = entry_ids
                .first()
                .and_then(|eid| self.entries.get(eid))
                .map(|e| WINDOW_MS - (now - e.started_at))
                .unwrap_or(WINDOW_MS);

            if quota_count >= max_requests {
                return self.bot_rejection(id, "inference_budget_requests", now, retry_after);
            }
            if quota_prompt + prompt_tokens > prompt_budget {
                return self.bot_rejection(id, "inference_budget_prompt_tokens", now, retry_after);
            }
            if quota_completion + completion_tokens > completion_budget {
                return self.bot_rejection(
                    id,
                    "inference_budget_completion_tokens",
                    now,
                    retry_after,
                );
            }
        }

        if self.prune_global(now, effects) && allow_pump {
            self.pump_waiters(input.pump_now, cfg, effects);
        }

        if self.global_bucket.in_flight >= cfg.max_in_flight && input.bypass && !granting_queued {
            if self.waiters.len() >= MAX_GLOBAL_WAITERS {
                return self.global_rejection("inference_budget_queue_full", now, 1000.0);
            }
            self.waiter_sequence += 1;
            let waiter_id = self.waiter_sequence;
            self.waiters.push_back(WaiterEntry {
                waiter_id,
                bot_id: id,
                enqueued_at: now,
                input,
            });
            let status = self.snapshot_bot(Some(id), cfg);
            return ReserveOutcome {
                ok: true,
                bypassed: true,
                queued: true,
                waiter_id: Some(waiter_id),
                reason: None,
                retry_after_ms: None,
                reservation: None,
                status: Some(status),
            };
        }

        if self.global_bucket.in_flight >= cfg.max_in_flight && !granting_queued {
            return self.global_rejection("inference_budget_global_concurrency", now, 1000.0);
        }

        if !input.bypass {
            let (
                _total,
                _bypassed,
                _p_sum,
                _c_sum,
                quota_count,
                quota_prompt,
                quota_completion,
                _cost,
            ) = self.bucket_metrics(&self.global_bucket.entry_ids);
            let retry_after = self
                .global_bucket
                .entry_ids
                .first()
                .and_then(|eid| self.entries.get(eid))
                .map(|e| WINDOW_MS - (now - e.started_at))
                .unwrap_or(WINDOW_MS);

            if quota_count >= cfg.max_requests {
                return self.global_rejection("inference_budget_global_requests", now, retry_after);
            }
            if quota_prompt + prompt_tokens > cfg.prompt_budget {
                return self.global_rejection(
                    "inference_budget_global_prompt_tokens",
                    now,
                    retry_after,
                );
            }
            if quota_completion + completion_tokens > cfg.completion_budget {
                return self.global_rejection(
                    "inference_budget_global_completion_tokens",
                    now,
                    retry_after,
                );
            }
        }

        self.next_seq_id += 1;
        let seq_id = self.next_seq_id;
        self.reservation_sequence += 1;
        let display_seq = self.reservation_sequence;
        let event = slice_utf16(input.event.as_deref().unwrap_or(""), "hot_decision", 48);
        let priority = slice_utf16(input.priority.as_deref().unwrap_or(""), "normal", 24);
        let entry = ReservationEntry {
            seq_id,
            id: format!("inference-{id}-{display_seq}"),
            bot_id: id,
            started_at: now,
            prompt_tokens,
            completion_tokens,
            reserved_prompt_tokens: prompt_tokens,
            reserved_completion_tokens: completion_tokens,
            cost: None,
            settled: false,
            expired: false,
            active: false,
            bypass: input.bypass,
            event,
            priority,
            global_slot_released: false,
            in_bot_bucket: true,
            in_global_bucket: true,
        };
        let snapshot = entry.snapshot();
        self.entries.insert(seq_id, entry);
        self.buckets
            .entry(id)
            .or_default()
            .entry_ids
            .push(seq_id);
        self.global_bucket.entry_ids.push(seq_id);
        self.global_bucket.in_flight = self.global_bucket.in_flight.saturating_add(1);

        let status = self.snapshot_bot(Some(id), cfg);
        ReserveOutcome {
            ok: true,
            bypassed: input.bypass,
            queued: false,
            waiter_id: None,
            reason: None,
            retry_after_ms: None,
            reservation: Some(snapshot),
            status: Some(status),
        }
    }

    pub fn mark_started(&mut self, seq_id: u64) -> bool {
        let Some(entry) = self.entries.get_mut(&seq_id) else {
            return false;
        };
        if entry.settled {
            return false;
        }
        entry.active = true;
        true
    }

    pub fn settle(
        &mut self,
        seq_id: u64,
        usage: UsageInput,
        pump_now: f64,
        cfg: &GlobalConfig,
    ) -> SettleOutcome {
        let Some(entry) = self.entries.get_mut(&seq_id) else {
            return SettleOutcome {
                settled: false,
                prompt_tokens: 0.0,
                completion_tokens: 0.0,
                total_tokens: 0.0,
                cost: None,
                effects: SideEffects::default(),
            };
        };
        if entry.settled {
            return SettleOutcome {
                settled: false,
                prompt_tokens: 0.0,
                completion_tokens: 0.0,
                total_tokens: 0.0,
                cost: None,
                effects: SideEffects::default(),
            };
        }

        let prompt = usage
            .prompt_tokens
            .filter(|v| v.is_finite() && *v >= 0.0)
            .unwrap_or(entry.reserved_prompt_tokens);
        let completion = usage
            .completion_tokens
            .filter(|v| v.is_finite() && *v >= 0.0)
            .unwrap_or(entry.reserved_completion_tokens);
        let total = prompt + completion;
        let cost = usage.cost.filter(|v| v.is_finite());

        entry.prompt_tokens = prompt;
        entry.completion_tokens = completion;
        entry.cost = cost;
        entry.settled = true;

        let should_pump = entry.in_global_bucket && !entry.global_slot_released;
        if should_pump {
            entry.global_slot_released = true;
            self.global_bucket.in_flight = self.global_bucket.in_flight.saturating_sub(1);
        }

        let mut effects = SideEffects::default();
        if should_pump {
            self.pump_waiters(pump_now, cfg, &mut effects);
        }

        SettleOutcome {
            settled: true,
            prompt_tokens: prompt,
            completion_tokens: completion,
            total_tokens: total,
            cost,
            effects,
        }
    }

    pub fn expire_reservation(
        &mut self,
        seq_id: u64,
        pump_now: f64,
        cfg: &GlobalConfig,
    ) -> (bool, SideEffects) {
        let mut effects = SideEffects::default();
        let Some(entry) = self.entries.get_mut(&seq_id) else {
            return (false, effects);
        };
        if entry.global_slot_released {
            return (false, effects);
        }
        entry.global_slot_released = true;
        entry.expired = true;
        entry.settled = true;
        self.global_bucket.in_flight = self.global_bucket.in_flight.saturating_sub(1);
        effects.expired_seq_ids.push(seq_id);
        self.pump_waiters(pump_now, cfg, &mut effects);
        (true, effects)
    }

    pub fn cancel_waiter(&mut self, waiter_id: u64) -> bool {
        if let Some(pos) = self.waiters.iter().position(|w| w.waiter_id == waiter_id) {
            self.waiters.remove(pos);
            true
        } else {
            false
        }
    }

    pub fn reset_bot(&mut self, bot_id: Option<i64>, pump_now: f64, cfg: &GlobalConfig) -> SideEffects {
        let mut effects = SideEffects::default();
        if let Some(id) = bot_id.filter(|&v| v > 0) {
            self.buckets.remove(&id);
            let mut matching_ids: Vec<u64> = self
                .entries
                .iter()
                .filter_map(|(&seq_id, entry)| (entry.bot_id == id).then_some(seq_id))
                .collect();
            matching_ids.sort_unstable();
            for seq_id in matching_ids {
                if let Some(mut entry) = self.entries.remove(&seq_id) {
                    entry.in_bot_bucket = false;
                    if entry.in_global_bucket && !entry.settled && !entry.global_slot_released {
                        entry.global_slot_released = true;
                        entry.expired = true;
                        entry.settled = true;
                        self.global_bucket.in_flight =
                            self.global_bucket.in_flight.saturating_sub(1);
                        effects.expired_seq_ids.push(seq_id);
                    }
                    entry.in_global_bucket = false;
                }
            }
            self.global_bucket.entry_ids.retain(|seq_id| {
                self.entries
                    .get(seq_id)
                    .map(|e| e.bot_id != id)
                    .unwrap_or(false)
            });
            let mut idx = self.waiters.len();
            while idx > 0 {
                idx -= 1;
                if self.waiters[idx].bot_id == id {
                    if let Some(w) = self.waiters.remove(idx) {
                        effects.cancelled_waiter_ids.push(w.waiter_id);
                    }
                }
            }
            effects.cancelled_waiter_ids.reverse();
        }
        self.pump_waiters(pump_now, cfg, &mut effects);
        effects
    }

    pub fn reset_all(&mut self) {
        self.buckets.clear();
        self.global_bucket.entry_ids.clear();
        self.global_bucket.in_flight = 0;
        self.global_bucket.last_denied_at = 0.0;
        self.global_bucket.last_denied_reason = None;
        self.entries.clear();
        self.waiters.clear();
        self.reservation_sequence = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(now: f64) -> ReserveInput {
        ReserveInput {
            now,
            pump_now: now,
            bypass: false,
            max_requests: None,
            prompt_budget: None,
            completion_budget: None,
            estimated_prompt_tokens: Some(0.0),
            max_completion_tokens: Some(0.0),
            event: None,
            priority: None,
        }
    }

    #[test]
    fn per_bot_and_global_quotas_plus_bypass() {
        let mut engine = InferenceBudgetEngine::new();
        let cfg = GlobalConfig::from_raw(Some(8.0), Some(320.0));

        let mut r1_in = req(1000.0);
        r1_in.event = Some("player_chat".to_string());
        r1_in.estimated_prompt_tokens = Some(40.0);
        r1_in.max_completion_tokens = Some(40.0);
        r1_in.max_requests = Some(2.0);
        r1_in.prompt_budget = Some(300.0);
        r1_in.completion_budget = Some(100.0);
        let (first, _) = engine.reserve(Some(2000201), r1_in, &cfg);
        assert!(first.ok);
        let seq1 = first.reservation.as_ref().unwrap().seq_id;
        let settled = engine.settle(
            seq1,
            UsageInput {
                prompt_tokens: Some(20.0),
                completion_tokens: Some(10.0),
                cost: Some(0.001),
            },
            1000.0,
            &cfg,
        );
        assert!(settled.settled);

        let mut r2_in = req(2000.0);
        r2_in.estimated_prompt_tokens = Some(260.0);
        r2_in.max_completion_tokens = Some(40.0);
        r2_in.max_requests = Some(2.0);
        r2_in.prompt_budget = Some(300.0);
        r2_in.completion_budget = Some(100.0);
        let (second, _) = engine.reserve(Some(2000201), r2_in, &cfg);
        assert!(second.ok);

        let (mid, _) = engine.status(Some(2000201), 2000.0, 2000.0, &cfg);
        assert_eq!(mid.requests, 2);
        assert_eq!(mid.prompt_tokens, 280.0);
        assert_eq!(mid.completion_tokens, 50.0);
        assert!((mid.cost - 0.001).abs() < 1e-12);

        let mut bypass_in = req(3000.0);
        bypass_in.bypass = true;
        bypass_in.estimated_prompt_tokens = Some(999.0);
        bypass_in.max_completion_tokens = Some(999.0);
        let (mandatory, _) = engine.reserve(Some(2000201), bypass_in, &cfg);
        assert!(mandatory.ok);
        assert!(mandatory.bypassed);
        let seq_m = mandatory.reservation.as_ref().unwrap().seq_id;
        engine.settle(
            seq_m,
            UsageInput {
                prompt_tokens: Some(30.0),
                completion_tokens: Some(12.0),
                cost: None,
            },
            3000.0,
            &cfg,
        );
        let (st, _) = engine.status(Some(2000201), 3000.0, 3000.0, &cfg);
        assert_eq!(st.bypassed_requests, 1);

        let mut denied_in = req(3000.0);
        denied_in.estimated_prompt_tokens = Some(1.0);
        denied_in.max_completion_tokens = Some(1.0);
        denied_in.max_requests = Some(2.0);
        denied_in.prompt_budget = Some(300.0);
        denied_in.completion_budget = Some(100.0);
        let (denied, _) = engine.reserve(Some(2000201), denied_in, &cfg);
        assert!(!denied.ok);
        assert_eq!(denied.reason.as_deref(), Some("inference_budget_requests"));
        assert!(denied.retry_after_ms.unwrap() > 0.0);

        // Sliding window expiry
        let mut after_in = req(62_001.0);
        after_in.estimated_prompt_tokens = Some(100.0);
        after_in.max_completion_tokens = Some(20.0);
        after_in.max_requests = Some(2.0);
        after_in.prompt_budget = Some(300.0);
        after_in.completion_budget = Some(100.0);
        let (after, _) = engine.reserve(Some(2000201), after_in, &cfg);
        assert!(after.ok);
    }

    #[test]
    fn active_lease_survives_window_and_abandoned_expires_into_waiter() {
        let mut engine = InferenceBudgetEngine::new();
        let cfg = GlobalConfig::from_raw(Some(1.0), Some(320.0));

        let (abandoned, _) = engine.reserve(Some(9403), req(2000.0), &cfg);
        assert!(abandoned.ok);
        let abandoned_id = abandoned.reservation.as_ref().unwrap().seq_id;

        let mut waiter_req = req(2001.0);
        waiter_req.bypass = true;
        waiter_req.priority = Some("interactive".to_string());
        let (queued, _) = engine.reserve(Some(9404), waiter_req, &cfg);
        assert!(queued.ok);
        assert!(queued.queued);
        let waiter_id = queued.waiter_id.unwrap();

        let (gs, effects) = engine.global_status(2000.0 + RESERVATION_TTL_MS + 1.0, 5000.0, &cfg);
        assert_eq!(effects.expired_seq_ids, vec![abandoned_id]);
        assert!(engine.is_expired(abandoned_id));
        assert_eq!(effects.pumped_waiters.len(), 1);
        assert_eq!(effects.pumped_waiters[0].waiter_id, waiter_id);
        assert!(effects.pumped_waiters[0].outcome.ok);
        assert_eq!(gs.in_flight, 1);

        // Late settle must fail
        let late = engine.settle(
            abandoned_id,
            UsageInput {
                prompt_tokens: None,
                completion_tokens: None,
                cost: None,
            },
            5000.0,
            &cfg,
        );
        assert!(!late.settled);

        engine.reset_all();
        assert_eq!(engine.bucket_count(), 0);

        let mut active_req = req(1000.0);
        active_req.bypass = true;
        let (active, _) = engine.reserve(Some(9440), active_req, &cfg);
        let active_id = active.reservation.as_ref().unwrap().seq_id;
        assert!(engine.mark_started(active_id));

        let mut behind_req = req(1001.0);
        behind_req.bypass = true;
        let (behind, _) = engine.reserve(Some(9441), behind_req, &cfg);
        assert!(behind.queued);

        let (gs2, eff2) = engine.global_status(1000.0 + RESERVATION_TTL_MS + 1.0, 70000.0, &cfg);
        assert!(eff2.expired_seq_ids.is_empty());
        assert_eq!(gs2.in_flight, 1);

        let settled = engine.settle(
            active_id,
            UsageInput {
                prompt_tokens: Some(200.0),
                completion_tokens: Some(30.0),
                cost: None,
            },
            70001.0,
            &cfg,
        );
        assert!(settled.settled);
        assert_eq!(settled.effects.pumped_waiters.len(), 1);
        assert!(settled.effects.pumped_waiters[0].outcome.ok);
    }

    #[test]
    fn queue_bound_cancel_and_reset_bot() {
        let mut engine = InferenceBudgetEngine::new();
        let cfg = GlobalConfig::from_raw(Some(1.0), Some(320.0));

        let (blocker, _) = engine.reserve(Some(9500), req(1000.0), &cfg);
        assert!(blocker.ok);

        for i in 0..MAX_GLOBAL_WAITERS {
            let mut w = req(1001.0 + i as f64);
            w.bypass = true;
            w.priority = Some("interactive".to_string());
            let (res, _) = engine.reserve(Some(9600 + i as i64), w, &cfg);
            assert!(res.ok && res.queued);
        }

        let mut overflow = req(2000.0);
        overflow.bypass = true;
        let (ov, _) = engine.reserve(Some(9999), overflow, &cfg);
        assert!(!ov.ok);
        assert_eq!(ov.reason.as_deref(), Some("inference_budget_queue_full"));

        // Reset one bot in the queue: cancels its waiter without dropping others
        let eff = engine.reset_bot(Some(9605), 2100.0, &cfg);
        assert_eq!(eff.cancelled_waiter_ids.len(), 1);
        assert_eq!(engine.waiter_count(), MAX_GLOBAL_WAITERS - 1);

        // Missing bot check
        let (missing, _) = engine.reserve(None, req(2100.0), &cfg);
        assert!(!missing.ok);
        assert_eq!(missing.reason.as_deref(), Some("missing_bot"));

        // Score ordering sanity
        assert!(
            waiter_admission_score("interactive", true, 5000.0)
                > waiter_admission_score("normal", false, 5000.0)
        );
        // NaN safety check on score and status
        assert_eq!(waiter_admission_score("normal", false, f64::NAN), 0.0);
        let (st_none, _) = engine.status(None, f64::NAN, 3000.0, &cfg);
        assert!(!st_none.has_last_denied_at);
        assert_eq!(st_none.requests, 0);
    }
}
