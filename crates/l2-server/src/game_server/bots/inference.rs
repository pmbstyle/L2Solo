//! Admission, accounting and delivery for optional bot model calls.
//! Budget time is monotonic real time, even in an accelerated world. The
//! caller keeps the continuation here and rechecks live authority on use.
use crate::config::open_router::Settings;
use crate::persistence::bot_chat::inference::{Audit, Charge};
use l2_bot_ops_core::inference_budget::{
    GlobalConfig, InferenceBudgetEngine, ReserveInput, UsageInput,
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};
mod transport;
use transport::{Done, Failure, Job, Usage, Worker};

const TIMEOUT: Duration = Duration::from_millis(3500);
const MAX_PROMPT: usize = 4800;
const MAX_COMPLETION: u32 = 1200;
const OPEN_FOR: Duration = Duration::from_secs(30);

pub(super) struct Request {
    pub bot: i64,
    pub event: &'static str,
    pub router: bool,
    pub messages: Vec<Value>,
    pub schema: Value,
    pub tokens: u32,
}
impl Request {
    fn encode(&self, cfg: &Settings) -> Option<(Vec<u8>, usize)> {
        if !(1..=MAX_COMPLETION).contains(&self.tokens) || self.bot <= 0 {
            return None;
        }
        let model = if self.router {
            cfg.router_model()
        } else {
            &cfg.model
        };
        let mut body = json!({
            "model":model, "messages":self.messages,
            "response_format":{"type":"json_schema","json_schema":{
                "name":self.event,"strict":cfg.strict,"schema":self.schema,
            }}
        });
        body[cfg.limit_field] = self.tokens.into();
        if let Some(t) = cfg.temperature {
            body["temperature"] = t.into();
        }
        if cfg.open_router() {
            if cfg.reasoning != "off" && self.event != "clan_strategy" {
                body["reasoning"] = json!({"effort":cfg.reasoning,"exclude":true});
            }
            let mut provider =
                json!({"allow_fallbacks":cfg.fallback,"require_parameters":cfg.parameters});
            if !cfg.providers.is_empty() {
                provider["order"] = json!(cfg.providers);
            }
            if let Some(s) = &cfg.sort {
                provider["sort"] = json!(s);
            }
            body["provider"] = provider;
            body["usage"] = json!({"include":true});
        } else {
            body["reasoning_effort"] = if cfg.reasoning == "off" || self.event == "clan_strategy" {
                "none"
            } else {
                cfg.reasoning
            }
            .into();
        }
        let wire = serde_json::to_string(&body).ok()?;
        let estimate = wire.encode_utf16().count().div_ceil(4);
        (estimate <= MAX_PROMPT).then(|| (wire.into_bytes(), estimate))
    }
}

#[derive(Clone, Copy, Default)]
struct Circuit {
    blocked: Option<Instant>,
    failures: u32,
}

struct Pending<T> {
    bot: i64,
    circuit: usize,
    task: T,
    started: Instant,
    deadline: Instant,
    validate: fn(&Value) -> bool,
}

#[derive(Default, Debug, Clone, Copy, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::game_server) struct Metrics {
    admitted: u64,
    denied: u64,
    success: u64,
    timeouts: u64,
    provider_errors: u64,
    schema_errors: u64,
    truncated: u64,
    circuit_rejected: u64,
    latency_ms: u64,
    prompt_tokens: u64,
    completion_tokens: u64,
    pending: usize,
}

pub(in crate::game_server) struct Gateway<T> {
    pub(super) catalog: model::Catalog,
    worker: Worker,
    settings: Arc<Settings>,
    started: Instant,
    circuits: [Circuit; 3],
    pending: HashMap<u64, Pending<T>>,
    limits: GlobalConfig,
    budget: InferenceBudgetEngine,
    timeout: Duration,
    pub(in crate::game_server) metrics: Metrics,
}
impl<T> Gateway<T> {
    pub(in crate::game_server) fn new(config: Option<&Arc<Settings>>) -> Option<Box<Self>> {
        let settings = std::sync::Arc::clone(config?);
        let worker = Worker::start(&settings)?;
        let limits = GlobalConfig::from_raw(Some(f64::from(settings.concurrency)), None);
        Some(Box::new(Self {
            catalog: Default::default(),
            worker,
            settings,
            limits,
            started: Instant::now(),
            circuits: [Circuit::default(); 3],
            pending: HashMap::new(),
            budget: InferenceBudgetEngine::new(),
            timeout: TIMEOUT,
            metrics: Metrics::default(),
        }))
    }
    pub(super) fn report(
        &self,
        bot: i64,
        player: Option<i64>,
        event: &'static str,
        channel: &'static str,
        start: i64,
        router: bool,
    ) -> Audit {
        let model = if router {
            self.settings.router_model()
        } else {
            &self.settings.model
        };
        Audit::new(bot, player, event, channel, start, model)
    }
    fn millis(&self, now: Instant) -> f64 {
        now.duration_since(self.started).as_secs_f64() * 1000.
    }
    /// Leave capacity for conversations when a server restores many
    /// autonomous clans together. A busy leader keeps their place.
    pub(super) fn background_room(&self) -> bool {
        self.pending.len() < (self.limits.max_in_flight as usize / 4).clamp(1, 4)
    }
    pub(super) fn working(&self, bot: i64) -> bool {
        self.pending.values().any(|p| p.bot == bot)
    }
    pub(super) fn active(&self) -> impl Iterator<Item = &T> {
        self.pending.values().map(|p| &p.task)
    }
    pub(super) fn submit(
        &mut self,
        r: Request,
        task: T,
        validate: fn(&Value) -> bool,
    ) -> Result<(), T> {
        let start = Instant::now();
        let (circuit, requests, prompt, completion, timeout) = match r.event {
            "clan_strategy" => (
                1,
                Some(1.),
                Some(1800.),
                Some(128.),
                Duration::from_secs(10),
            ),
            "clan_titles" => (
                2,
                Some(2.),
                Some(3500.),
                Some(1500.),
                Duration::from_secs(30),
            ),
            _ => (0, None, None, None, self.timeout),
        };
        if self.circuits[circuit]
            .blocked
            .is_some_and(|until| start < until)
        {
            self.metrics.circuit_rejected += 1;
            return Err(task);
        }
        if self.worker.jobs.is_closed() || self.pending.len() >= self.limits.max_in_flight as usize
        {
            self.metrics.denied += 1;
            return Err(task);
        }
        let Some((body, estimate)) = r.encode(&self.settings) else {
            self.metrics.denied += 1;
            return Err(task);
        };
        if prompt.is_some_and(|limit| estimate as f64 > limit) {
            self.metrics.denied += 1;
            return Err(task);
        }
        let now = self.millis(start);
        let (reserved, _) = self.budget.reserve(
            Some(r.bot),
            ReserveInput {
                now,
                pump_now: now,
                bypass: false,
                max_requests: requests,
                prompt_budget: prompt,
                completion_budget: completion,
                estimated_prompt_tokens: Some(estimate as f64),
                max_completion_tokens: Some(f64::from(r.tokens)),
                event: Some(r.event.to_owned()),
                priority: (circuit != 0).then(|| "background".to_owned()),
            },
            &self.limits,
        );
        let Some(ticket) = reserved.reservation else {
            self.metrics.denied += 1;
            return Err(task);
        };
        let id = ticket.seq_id;
        let deadline = start + timeout;
        if self
            .worker
            .jobs
            .try_send(Job { id, deadline, body })
            .is_err()
        {
            self.budget.settle(
                id,
                UsageInput {
                    prompt_tokens: Some(0.),
                    completion_tokens: Some(0.),
                    cost: None,
                },
                now,
                &self.limits,
            );
            self.metrics.denied += 1;
            return Err(task);
        }
        self.budget.mark_started(id);
        self.pending.insert(
            id,
            Pending {
                bot: r.bot,
                circuit,
                task,
                started: start,
                deadline,
                validate,
            },
        );
        self.metrics.admitted += 1;
        self.metrics.pending = self.pending.len();
        Ok(())
    }

    pub(super) fn poll(&mut self) -> Option<(T, Option<Value>, Charge)> {
        if self.pending.is_empty() {
            return None;
        }
        let now = Instant::now();
        let (id, pending, reply) = loop {
            if let Ok(Done { id, result }) = self.worker.done.try_recv() {
                if let Some(p) = self.pending.remove(&id) {
                    break (id, p, result);
                }
                continue;
            }
            // A stopped runtime must never strand an actor. Allow one frame
            // for the worker's timeout notification before expiring it here.
            let closed = self.worker.done.is_closed();
            let id = self
                .pending
                .iter()
                .find(|(_, p)| closed || now > p.deadline + Duration::from_millis(250))
                .map(|(&id, _)| id)?;
            break (
                id,
                self.pending.remove(&id)?,
                Err(if closed {
                    Failure::Provider
                } else {
                    Failure::Timeout
                }),
            );
        };
        let mut used = Usage::default();
        let result = reply.and_then(|r| {
            used = r.usage;
            if now > pending.deadline + Duration::from_millis(250) {
                return Err(Failure::Timeout);
            }
            (pending.validate)(&r.data)
                .then_some(r.data)
                .ok_or(Failure::Schema)
        });
        let settled = self.budget.settle(
            id,
            UsageInput {
                prompt_tokens: used.prompt_tokens.map(f64::from),
                completion_tokens: used.completion_tokens.map(f64::from),
                cost: used.cost,
            },
            self.millis(now),
            &self.limits,
        );
        self.metrics.prompt_tokens += settled.prompt_tokens as u64;
        self.metrics.completion_tokens += settled.completion_tokens as u64;
        self.metrics.pending = self.pending.len();
        self.metrics.latency_ms += now.duration_since(pending.started).as_millis() as u64;
        let circuit = &mut self.circuits[pending.circuit];
        match result {
            Ok(_) => {
                self.metrics.success += 1;
                circuit.failures = 0;
            }
            Err(reason) => {
                match reason {
                    Failure::Timeout => self.metrics.timeouts += 1,
                    Failure::Schema => self.metrics.schema_errors += 1,
                    Failure::Truncated => self.metrics.truncated += 1,
                    Failure::Provider => self.metrics.provider_errors += 1,
                }
                circuit.failures += 1;
                if circuit.failures >= 3 {
                    circuit.blocked = Some(now + OPEN_FOR);
                    circuit.failures = 0;
                }
            }
        }
        let charge = Charge {
            prompt: settled.prompt_tokens as u64,
            completion: settled.completion_tokens as u64,
            cost: settled.cost,
            failure: result.as_ref().err().map(|e| match e {
                Failure::Timeout => "timeout",
                Failure::Provider => "provider_error",
                Failure::Schema => "schema_error",
                Failure::Truncated => "output_truncated",
            }),
        };
        Some((pending.task, result.ok(), charge))
    }
}
#[cfg(test)]
pub(super) mod tests;

use super::companions::dialogue::model;
use crate::game_server::{LoadedWorldData, OutboundCmd, WorldState};

pub(in crate::game_server) enum Work {
    Dialogue(Box<model::Utterance>),
    Route(Box<model::route::Selection>),
    Strategy(Box<super::living_world::strategy::Question>),
    Titles(Box<super::living_world::titles::Question>),
}

impl Work {
    pub(super) fn connection(&self) -> Option<u64> {
        match self {
            Self::Dialogue(task) => Some(task.cid),
            Self::Route(task) => Some(task.cid),
            Self::Strategy(_) | Self::Titles(_) => None,
        }
    }
}
pub(in crate::game_server) fn tick(
    rt: &crate::game_server::GameRuntime,
    state: &mut WorldState,
    out: &mut Vec<OutboundCmd>,
) {
    // Bound the world work per tick even after a burst of HTTP completions.
    for _ in 0..8 {
        let Some((work, data, charge)) = state.sim.inference.as_mut().and_then(|g| g.poll()) else {
            break;
        };
        match work {
            Work::Dialogue(mut job) => {
                job.audit.charge(charge);
                model::finish(rt, state, job, data, out);
            }
            Work::Strategy(job) => {
                super::living_world::strategy::receive(&mut state.sim.living, job, data, charge);
            }
            Work::Titles(job) => {
                super::living_world::titles::receive(&mut state.sim.living, job, data, charge);
            }
            Work::Route(mut job) => {
                job.audit.charge(charge);
                model::route::finish(&rt.world_data, state, job, data, out);
            }
        }
    }
}

pub(in crate::game_server) fn start(
    world: &LoadedWorldData,
    settings: Option<&Arc<Settings>>,
) -> Option<Box<Gateway<Work>>> {
    let mut g = Gateway::new(settings)?;
    g.catalog = model::Catalog::build(world);
    Some(g)
}
