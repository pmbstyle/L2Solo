//! Thin Node-API adapter for `l2_bot_ops_core::inference_budget`.

use l2_bot_ops_core::inference_budget::{
    waiter_admission_score, BotStatusSnapshot, GlobalConfig, GlobalStatusSnapshot,
    InferenceBudgetEngine, ReservationSnapshot, ReserveInput, ReserveOutcome, SideEffects,
    UsageInput,
};
use napi_derive::napi;

const MAX_SAFE_INT_F64: f64 = 9_007_199_254_740_991.0;

fn valid_bot_id(value: Option<f64>) -> Option<i64> {
    let v = value?;
    if v.is_finite() && v > 0.0 && v.fract() == 0.0 && v <= MAX_SAFE_INT_F64 {
        Some(v as i64)
    } else {
        None
    }
}

fn valid_seq_id(value: f64) -> Option<u64> {
    if value.is_finite() && value > 0.0 && value.fract() == 0.0 && value <= MAX_SAFE_INT_F64 {
        Some(value as u64)
    } else {
        None
    }
}

#[napi(object)]
pub struct JsGlobalConfig {
    pub max_concurrent_requests: Option<f64>,
    pub max_tokens: Option<f64>,
}

#[napi(object)]
pub struct JsReserveInput {
    pub now: f64,
    pub pump_now: f64,
    pub bypass: Option<bool>,
    pub max_requests: Option<f64>,
    pub prompt_budget: Option<f64>,
    pub completion_budget: Option<f64>,
    pub estimated_prompt_tokens: Option<f64>,
    pub max_completion_tokens: Option<f64>,
    pub event: Option<String>,
    pub priority: Option<String>,
}

#[napi(object)]
pub struct JsUsageInput {
    pub prompt_tokens: Option<f64>,
    pub completion_tokens: Option<f64>,
    pub cost: Option<f64>,
}

#[napi(object)]
pub struct JsReservationSnapshot {
    pub id: String,
    pub seq_id: f64,
    pub bot_id: f64,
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

#[napi(object)]
pub struct JsGlobalStatusSnapshot {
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

#[napi(object)]
pub struct JsBotStatusSnapshot {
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
    pub global: JsGlobalStatusSnapshot,
}

#[napi(object)]
pub struct JsReserveOutcome {
    pub ok: bool,
    pub bypassed: bool,
    pub queued: bool,
    pub waiter_id: Option<f64>,
    pub reason: Option<String>,
    pub retry_after_ms: Option<f64>,
    pub reservation: Option<JsReservationSnapshot>,
    pub status: Option<JsBotStatusSnapshot>,
}

#[napi(object)]
pub struct JsPumpedWaiter {
    pub waiter_id: f64,
    pub outcome: JsReserveOutcome,
}

#[napi(object)]
pub struct JsSideEffects {
    pub expired_seq_ids: Vec<f64>,
    pub cancelled_waiter_ids: Vec<f64>,
    pub pumped_waiters: Vec<JsPumpedWaiter>,
}

#[napi(object)]
pub struct JsReserveCallResult {
    pub outcome: JsReserveOutcome,
    pub effects: JsSideEffects,
}

#[napi(object)]
pub struct JsSettleResult {
    pub settled: bool,
    pub prompt_tokens: f64,
    pub completion_tokens: f64,
    pub total_tokens: f64,
    pub cost: Option<f64>,
    pub effects: JsSideEffects,
}

#[napi(object)]
pub struct JsExpireResult {
    pub expired: bool,
    pub effects: JsSideEffects,
}

#[napi(object)]
pub struct JsBotStatusCallResult {
    pub status: JsBotStatusSnapshot,
    pub effects: JsSideEffects,
}

#[napi(object)]
pub struct JsGlobalStatusCallResult {
    pub status: JsGlobalStatusSnapshot,
    pub effects: JsSideEffects,
}

fn to_global_cfg(cfg: &JsGlobalConfig) -> GlobalConfig {
    GlobalConfig::from_raw(cfg.max_concurrent_requests, cfg.max_tokens)
}

fn map_reservation(r: ReservationSnapshot) -> JsReservationSnapshot {
    JsReservationSnapshot {
        id: r.id,
        seq_id: r.seq_id as f64,
        bot_id: r.bot_id as f64,
        started_at: r.started_at,
        prompt_tokens: r.prompt_tokens,
        completion_tokens: r.completion_tokens,
        reserved_prompt_tokens: r.reserved_prompt_tokens,
        reserved_completion_tokens: r.reserved_completion_tokens,
        settled: r.settled,
        bypass: r.bypass,
        event: r.event,
        priority: r.priority,
    }
}

fn map_global_status(g: GlobalStatusSnapshot) -> JsGlobalStatusSnapshot {
    JsGlobalStatusSnapshot {
        enabled: g.enabled,
        window_ms: g.window_ms,
        in_flight: g.in_flight,
        max_in_flight: g.max_in_flight,
        requests: g.requests,
        max_requests: g.max_requests,
        prompt_tokens: g.prompt_tokens,
        prompt_budget: g.prompt_budget,
        completion_tokens: g.completion_tokens,
        completion_budget: g.completion_budget,
        remaining_requests: g.remaining_requests,
        remaining_prompt_tokens: g.remaining_prompt_tokens,
        remaining_completion_tokens: g.remaining_completion_tokens,
        next_reset_at: g.next_reset_at,
        last_denied_reason: g.last_denied_reason,
        last_denied_at: g.last_denied_at,
        queued_requests: g.queued_requests,
    }
}

fn map_bot_status(s: BotStatusSnapshot) -> JsBotStatusSnapshot {
    JsBotStatusSnapshot {
        enabled: s.enabled,
        window_ms: s.window_ms,
        requests: s.requests,
        bypassed_requests: s.bypassed_requests,
        max_requests: s.max_requests,
        prompt_tokens: s.prompt_tokens,
        prompt_budget: s.prompt_budget,
        completion_tokens: s.completion_tokens,
        completion_budget: s.completion_budget,
        cost: s.cost,
        remaining_requests: s.remaining_requests,
        remaining_prompt_tokens: s.remaining_prompt_tokens,
        remaining_completion_tokens: s.remaining_completion_tokens,
        next_reset_at: s.next_reset_at,
        last_denied_reason: s.last_denied_reason,
        has_last_denied_at: s.has_last_denied_at,
        last_denied_at: s.last_denied_at,
        global: map_global_status(s.global),
    }
}

fn map_reserve_outcome(o: ReserveOutcome) -> JsReserveOutcome {
    JsReserveOutcome {
        ok: o.ok,
        bypassed: o.bypassed,
        queued: o.queued,
        waiter_id: o.waiter_id.map(|id| id as f64),
        reason: o.reason,
        retry_after_ms: o.retry_after_ms,
        reservation: o.reservation.map(map_reservation),
        status: o.status.map(map_bot_status),
    }
}

fn map_effects(e: SideEffects) -> JsSideEffects {
    JsSideEffects {
        expired_seq_ids: e.expired_seq_ids.into_iter().map(|id| id as f64).collect(),
        cancelled_waiter_ids: e
            .cancelled_waiter_ids
            .into_iter()
            .map(|id| id as f64)
            .collect(),
        pumped_waiters: e
            .pumped_waiters
            .into_iter()
            .map(|pw| JsPumpedWaiter {
                waiter_id: pw.waiter_id as f64,
                outcome: map_reserve_outcome(pw.outcome),
            })
            .collect(),
    }
}

#[napi]
pub fn bot_inference_budget_waiter_score(priority: String, bypass: bool, waited_ms: f64) -> f64 {
    waiter_admission_score(&priority, bypass, waited_ms)
}

#[napi]
pub struct BotInferenceBudgetNative {
    engine: InferenceBudgetEngine,
}

impl Default for BotInferenceBudgetNative {
    fn default() -> Self {
        Self::new()
    }
}

#[napi]
impl BotInferenceBudgetNative {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            engine: InferenceBudgetEngine::new(),
        }
    }

    #[napi]
    pub fn reserve(
        &mut self,
        bot_id: Option<f64>,
        input: JsReserveInput,
        cfg: JsGlobalConfig,
    ) -> JsReserveCallResult {
        let req = ReserveInput {
            now: input.now,
            pump_now: input.pump_now,
            bypass: input.bypass.unwrap_or(false),
            max_requests: input.max_requests,
            prompt_budget: input.prompt_budget,
            completion_budget: input.completion_budget,
            estimated_prompt_tokens: input.estimated_prompt_tokens,
            max_completion_tokens: input.max_completion_tokens,
            event: input.event,
            priority: input.priority,
        };
        let (outcome, effects) = self
            .engine
            .reserve(valid_bot_id(bot_id), req, &to_global_cfg(&cfg));
        JsReserveCallResult {
            outcome: map_reserve_outcome(outcome),
            effects: map_effects(effects),
        }
    }

    #[napi]
    pub fn mark_started(&mut self, seq_id: f64) -> bool {
        valid_seq_id(seq_id)
            .map(|id| self.engine.mark_started(id))
            .unwrap_or(false)
    }

    #[napi]
    pub fn settle(
        &mut self,
        seq_id: f64,
        usage: Option<JsUsageInput>,
        pump_now: f64,
        cfg: JsGlobalConfig,
    ) -> JsSettleResult {
        let Some(id) = valid_seq_id(seq_id) else {
            return JsSettleResult {
                settled: false,
                prompt_tokens: 0.0,
                completion_tokens: 0.0,
                total_tokens: 0.0,
                cost: None,
                effects: JsSideEffects {
                    expired_seq_ids: Vec::new(),
                    cancelled_waiter_ids: Vec::new(),
                    pumped_waiters: Vec::new(),
                },
            };
        };
        let usage_in = UsageInput {
            prompt_tokens: usage.as_ref().and_then(|u| u.prompt_tokens),
            completion_tokens: usage.as_ref().and_then(|u| u.completion_tokens),
            cost: usage.as_ref().and_then(|u| u.cost),
        };
        let out = self
            .engine
            .settle(id, usage_in, pump_now, &to_global_cfg(&cfg));
        JsSettleResult {
            settled: out.settled,
            prompt_tokens: out.prompt_tokens,
            completion_tokens: out.completion_tokens,
            total_tokens: out.total_tokens,
            cost: out.cost,
            effects: map_effects(out.effects),
        }
    }

    #[napi]
    pub fn expire_reservation(
        &mut self,
        seq_id: f64,
        pump_now: f64,
        cfg: JsGlobalConfig,
    ) -> JsExpireResult {
        let Some(id) = valid_seq_id(seq_id) else {
            return JsExpireResult {
                expired: false,
                effects: JsSideEffects {
                    expired_seq_ids: Vec::new(),
                    cancelled_waiter_ids: Vec::new(),
                    pumped_waiters: Vec::new(),
                },
            };
        };
        let (expired, effects) = self
            .engine
            .expire_reservation(id, pump_now, &to_global_cfg(&cfg));
        JsExpireResult {
            expired,
            effects: map_effects(effects),
        }
    }

    #[napi]
    pub fn cancel_waiter(&mut self, waiter_id: f64) -> bool {
        valid_seq_id(waiter_id)
            .map(|id| self.engine.cancel_waiter(id))
            .unwrap_or(false)
    }

    #[napi]
    pub fn status(
        &mut self,
        bot_id: Option<f64>,
        now: f64,
        pump_now: f64,
        cfg: JsGlobalConfig,
    ) -> JsBotStatusCallResult {
        let (status, effects) = self.engine.status(
            valid_bot_id(bot_id),
            now,
            pump_now,
            &to_global_cfg(&cfg),
        );
        JsBotStatusCallResult {
            status: map_bot_status(status),
            effects: map_effects(effects),
        }
    }

    #[napi]
    pub fn global_status(
        &mut self,
        now: f64,
        pump_now: f64,
        cfg: JsGlobalConfig,
    ) -> JsGlobalStatusCallResult {
        let (status, effects) = self
            .engine
            .global_status(now, pump_now, &to_global_cfg(&cfg));
        JsGlobalStatusCallResult {
            status: map_global_status(status),
            effects: map_effects(effects),
        }
    }

    #[napi]
    pub fn reset_bot(
        &mut self,
        bot_id: Option<f64>,
        pump_now: f64,
        cfg: JsGlobalConfig,
    ) -> JsSideEffects {
        map_effects(
            self.engine
                .reset_bot(valid_bot_id(bot_id), pump_now, &to_global_cfg(&cfg)),
        )
    }

    #[napi]
    pub fn reset_all(&mut self) {
        self.engine.reset_all();
    }

    #[napi]
    pub fn bucket_count(&self) -> u32 {
        self.engine.bucket_count()
    }

    #[napi]
    pub fn max_queued_waiter_score(&self, now: f64) -> f64 {
        self.engine.max_queued_waiter_score(now)
    }
}
