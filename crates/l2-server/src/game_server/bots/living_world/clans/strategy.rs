//! An autonomous clan keeps one persistent strategic objective. Without
//! inference and without an imported JS objective, no per-clan work is due.
//! Advance at most one clan per pulse. Nothing waits for a provider or writer.
use super::*;
use crate::config::management::Management;
use crate::game_server::{
    WorldState,
    bots::inference::{Gateway, Request, Work},
};
use crate::persistence::{
    bot_chat::inference::{Audit, Charge},
    bot_clans::strategy::Input,
};
use l2_clan_core::strategy_equip as policy;
use projection::View;
use serde_json::{Value, json};
mod decision;
mod progress;
mod projection;

fn values(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}
fn string(v: &Value) -> Option<String> {
    v.as_str().map(str::to_owned)
}
fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or_default().max(0.)
}
fn positive(first: &Value, second: &Value) -> f64 {
    let n = num(first);
    if n > 0. { n } else { num(second) }
}
fn numeric(n: f64) -> Value {
    if n.fract() == 0. {
        (n as i64).into()
    } else {
        n.into()
    }
}

#[derive(Default)]
pub(in crate::game_server::bots) struct Board {
    cursor: usize,
    next: HashMap<i64, i64>,
    saved: HashMap<i64, Value>,
    ready: VecDeque<(Box<Question>, Reply)>,
}
impl Board {
    pub(in crate::game_server::bots::living_world) fn restore(&mut self, db: &WorldStore) {
        if let Ok(rows) = db.saved_bot_strategies() {
            self.saved = rows.into_iter().collect()
        }
    }
    pub(super) fn reviewed(&self, id: i64) -> bool {
        self.next.get(&id).is_some_and(|&t| t != i64::MAX)
    }
    pub(super) fn current(&self, id: i64) -> Option<&Value> {
        self.saved.get(&id).filter(|s| s["status"] == "active")
    }
    pub(super) fn allows(&self, id: i64, kind: &str) -> bool {
        self.current(id).is_none_or(|s| {
            policy::spending_allowed(
                true,
                Some("autonomous"),
                Some(1.),
                Some("active"),
                s["objective"].as_str(),
                kind,
            )
        })
    }
    pub(super) fn hall(&self, id: i64) -> Option<i64> {
        self.current(id)
            .and_then(|s| s["target"]["hallId"].as_i64())
    }
    pub(super) fn wake(&mut self, id: i64) {
        if self.saved.contains_key(&id) && self.next.get(&id) != Some(&i64::MAX) {
            self.next.remove(&id);
        }
    }
}

impl LivingWorld {
    pub(in crate::game_server) fn has_clan_objectives(&self) -> bool {
        !self.strategies.saved.is_empty()
    }
}

pub(in crate::game_server) struct Question {
    id: i64,
    leader: i64,
    key: String,
    decision: i64,
    estimate: usize,
    audit: Audit,
}
#[derive(Default)]
struct Reply {
    data: Option<Value>,
    failure: Option<&'static str>,
    prompt: u64,
    completion: u64,
    requests: u64,
    estimate: usize,
}

pub(in crate::game_server::bots) fn receive(
    l: &mut LivingWorld,
    mut job: Box<Question>,
    data: Option<Value>,
    charge: Charge,
) {
    let reply = Reply {
        data,
        failure: charge.failure,
        prompt: charge.prompt,
        completion: charge.completion,
        requests: 1,
        estimate: job.estimate,
    };
    job.audit.charge(charge);
    l.strategies.ready.push_back((job, reply));
}

pub(in crate::game_server) fn tick(
    world: &LoadedWorldData,
    store: &Mutex<WorldStore>,
    state: &mut WorldState,
    now: i64,
) {
    let sim = &mut state.sim;
    let cfg = &sim.config.clan_simulation;
    if !cfg.enabled || !cfg.management.enabled {
        return;
    }
    let g = sim
        .inference
        .as_deref_mut()
        .filter(|_| cfg.management.model_goals);
    advance(
        world,
        store,
        &mut sim.living,
        g,
        &cfg.management,
        sim.config.effective_max_level(),
        now,
    );
}

fn advance(
    w: &LoadedWorldData,
    store: &Mutex<WorldStore>,
    l: &mut LivingWorld,
    g: Option<&mut Gateway<Work>>,
    cfg: &Management,
    cap: u32,
    now: i64,
) {
    let board = &mut l.strategies;
    let id = if let Some((task, _)) = board.ready.front() {
        task.id
    } else {
        if l.clans.is_empty() || (g.is_none() && board.saved.is_empty()) {
            return;
        }
        let idx = board.cursor % l.clans.len();
        board.cursor = idx + 1;
        let id = l.clans[idx].id;
        if g.as_ref()
            .is_some_and(|g| !g.background_room() || g.working(l.clans[idx].leader_id))
        {
            return;
        }
        if g.is_none() && !board.saved.contains_key(&id)
            || board.next.get(&id).is_some_and(|t| *t > now)
        {
            return;
        }
        id
    };
    let Ok(mut db) = store.try_lock() else {
        l.work.clan_deferrals += 1;
        return;
    };
    let (mut task, mut reply) = match board.ready.pop_front() {
        Some((task, reply)) => (Some(task), reply),
        None => (None, Reply::default()),
    };
    board.next.insert(id, now.saturating_add(cfg.review_ms));
    let result = review(w, &mut db, l, g, cfg, cap, now, id, &mut task, &mut reply);
    let outcome = match result {
        Ok(Outcome::Waiting) => {
            l.strategies.next.insert(id, i64::MAX);
            return;
        }
        Ok(Outcome::Skip) => "actor_changed",
        Ok(Outcome::Done) => {
            if reply.failure.is_some() {
                "fallback"
            } else {
                "success"
            }
        }
        Err(e) => {
            l.strategies
                .next
                .insert(id, now.saturating_add(cfg.retry_ms.min(5000)));
            l.finance_failure(id, &e);
            "commit_failed"
        }
    };
    if let Some(mut job) = task {
        if let Some(reason) = reply.failure {
            job.audit.reject(reason);
        }
        l.record_model_turn(job.audit.finish(now, outcome))
    }
}

enum Outcome {
    Waiting,
    Skip,
    Done,
}

#[allow(clippy::too_many_arguments)]
fn review(
    w: &LoadedWorldData,
    db: &mut WorldStore,
    l: &mut LivingWorld,
    mut g: Option<&mut Gateway<Work>>,
    cfg: &Management,
    cap: u32,
    now: i64,
    id: i64,
    task: &mut Option<Box<Question>>,
    reply: &mut Reply,
) -> io::Result<Outcome> {
    let Some(c) = l.clans.iter().find(|c| c.id == id) else {
        l.strategies.saved.remove(&id);
        l.strategies.next.remove(&id);
        return Ok(Outcome::Skip);
    };
    let Some(ledger) = db.strategy_input(c.account(), &c.members)? else {
        l.strategies.saved.remove(&id);
        return Ok(Outcome::Skip);
    };
    if g.is_none() && ledger.previous().is_none() {
        l.strategies.saved.remove(&id);
        return Ok(Outcome::Skip);
    }
    let last = ledger
        .previous()
        .map_or(0, |s| num(&s["lastDecisionAt"]) as i64);
    if task
        .as_ref()
        .is_some_and(|q| q.leader != c.leader_id || q.decision != last)
    {
        l.strategies.next.remove(&id);
        return Ok(Outcome::Skip);
    }
    let discover = task.is_some() || ledger.previous().is_none();
    let Some(mut view) = projection::project(l, w, db, c, &ledger, cap, now, discover) else {
        return Ok(Outcome::Skip);
    };
    let mut prev = ledger.previous().cloned();
    if let Some(s) = prev.as_mut() {
        progress::refresh(s, &view, &ledger, now)
    }
    let held =
        view.committed || task.is_none() && !progress::due(prev.as_ref(), &view.snap, cfg, now);
    let next = if held {
        let Some(previous) = prev.as_ref() else {
            return Ok(Outcome::Skip);
        };
        previous.clone()
    } else {
        if !discover
            && c.level >= 3
            && let Some(planning) = projection::project(l, w, db, c, &ledger, cap, now, true)
        {
            view = planning;
        }
        if let Some(job) = task.as_ref() {
            if job.key != view.snap.key {
                reply.failure = Some("strategy_inputs_changed");
                reply.data = None
            }
        } else if let Some(gateway) = g.as_mut().filter(|_| view.snap.candidates.len() > 1) {
            let r = decision::request(c, &view.snap, prev.as_ref());
            reply.estimate = json!({"messages":r.messages,"responseSchema":r.schema})
                .to_string()
                .encode_utf16()
                .count()
                .div_ceil(4);
            if reply.estimate > 1800 {
                reply.failure = Some("strategy_prompt_budget")
            } else {
                let audit = gateway.report(c.leader_id, None, decision::EVENT, "clan", now, false);
                let job = Question {
                    id,
                    leader: c.leader_id,
                    key: view.snap.key.clone(),
                    decision: last,
                    estimate: reply.estimate,
                    audit,
                };
                if gateway
                    .submit(r, Work::Strategy(Box::new(job)), decision::valid)
                    .is_ok()
                {
                    return Ok(Outcome::Waiting);
                }
                reply.failure = Some("strategy_unavailable");
            }
        }
        progress::select(prev.as_ref(), &view, &ledger, reply, cfg, now)
    };
    let mut changed = false;
    if Some(&next) != ledger.previous() {
        changed =
            db.save_bot_strategy(c.account(), &c.members, &ledger, &next, prev.as_ref(), now)?;
    }
    if changed {
        if !l.finance.reviews.contains(&id) {
            l.finance.reviews.push_back(id)
        }
        l.finance.passes.remove(&id);
        l.push_event(
            "clan",
            format!(
                "Clan {id} chose {}",
                next["label"].as_str().unwrap_or_default()
            ),
            now,
            2,
        );
    }
    let retry = num(&next["retryAt"]) as i64;
    if retry > now {
        l.strategies
            .next
            .entry(id)
            .and_modify(|v| *v = (*v).min(retry));
    }
    l.strategies.saved.insert(id, next);
    Ok(if held { Outcome::Skip } else { Outcome::Done })
}

#[cfg(test)]
mod tests;
