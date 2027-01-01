//! Mixed-party ground loot. Only a real monster drop assigned to this
//! party enters the queue. It remains visible and clickable by players.
//! A task stores an ID, never a second copy of the item.
use super::motion::{Goal, Outcome, Walk};
use super::*;
use crate::game_server::bots::companions::orders::{Motion, Pull};
use l2_bot_ai_planning_core::party_companion_planning as js;
use std::collections::{HashMap, VecDeque};

mod settlement;

#[derive(Default)]
pub(in crate::game_server::bots) struct Claims(HashMap<u64, Run>);
struct Run {
    leader: i64,
    pending: VecDeque<(u32, u64)>,
    picker: Option<i64>,
    blocked: Vec<(i64, u64)>,
    next: u64,
    walk: Walk,
}

impl Claims {
    pub(in crate::game_server::bots) fn pause(&mut self, party: u64) {
        if let Some(run) = self.0.get_mut(&party) {
            run.reset()
        }
    }
    pub(in crate::game_server::bots) fn walking(&self, id: i64) -> bool {
        self.0.values().any(|r| r.picker == Some(id))
    }
    pub(in crate::game_server::bots) fn release(&mut self, id: i64) {
        for r in self.0.values_mut().filter(|r| r.picker == Some(id)) {
            r.reset();
        }
    }
}

impl Run {
    fn new(leader: i64) -> Self {
        Self {
            leader,
            pending: VecDeque::new(),
            picker: None,
            blocked: Vec::new(),
            next: 0,
            walk: Default::default(),
        }
    }
    fn reset(&mut self) {
        self.picker = None;
        self.walk = Walk::default();
    }
    fn advance(&mut self, now: u64) {
        self.pending.pop_front();
        self.blocked.clear();
        self.reset();
        self.next = now.saturating_add(300);
    }
}

pub(in crate::game_server) fn register(state: &mut WorldState, killer: i64, ground: u32) {
    let Some((pid, group)) = state.sim.parties.group_for_char(killer) else {
        return;
    };
    let leader = group.roster.leader();
    let l = &state.sim.living;
    if !group
        .roster
        .members()
        .iter()
        .any(|id| l.by_id.contains_key(id))
    {
        return;
    }
    let expires = (state.epoch_now_ms().max(0) as u64).saturating_add(60_000);
    let vis = &mut state.sim.living.bot_visibility;
    let run = vis
        .party_loot
        .0
        .entry(pid)
        .or_insert_with(|| Run::new(leader));
    if run.leader != leader {
        if state.sim.parties.squad(pid).is_some() {
            run.leader = leader;
        } else {
            *run = Run::new(leader);
        }
    }
    if run.pending.len() >= 128 {
        run.pending.pop_front();
        run.blocked.clear();
        run.reset();
    }
    run.pending.push_back((ground, expires));
    state.sim.living.work.ground_drops += 1;
}

/// Leave the ordinary player path untouched for personal drops, collars,
/// unrelated parties and all player-only groups.
pub(in crate::game_server) fn player_pickup(
    world: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    player: i64,
    ground: u32,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let Some((pid, g)) = state.sim.parties.group_for_char(player) else {
        return false;
    };
    let Some(run) = state.sim.living.bot_visibility.party_loot.0.get(&pid) else {
        return false;
    };
    if run.leader != g.roster.leader() || !run.pending.iter().any(|&(i, _)| i == ground) {
        return false;
    }
    if !g
        .roster
        .members()
        .iter()
        .any(|id| state.sim.living.by_id.contains_key(id))
    {
        return false;
    }
    state.sim.living.finish_checkpoint(true);
    let result = settlement::claim(world, store, state, pid, player, ground, false, out);
    match result {
        settlement::Result::Done => {
            if let Some(r) = state.sim.living.bot_visibility.party_loot.0.get_mut(&pid) {
                if r.pending.front().is_some_and(|&(id, _)| id == ground) {
                    r.blocked.clear();
                    r.reset();
                }
                r.pending.retain(|&(id, _)| id != ground);
            }
        }
        _ => {
            if let Some(&cid) = state.char_to_conn.get(&player) {
                queue_send(
                    &mut state.sessions,
                    cid,
                    &l2_c4_protocol::game_responses::encode_action_failed(),
                    out,
                );
            }
        }
    }
    true
}

fn available(state: &WorldState, id: i64, at: &ground_items::GroundItem, now: u64) -> Option<f64> {
    let l = &state.sim.living;
    let b = &l.bots[*l.by_id.get(&id)?];
    let vis = &l.bot_visibility;
    let rules = vis.orders.rules(id);
    if !rules.loot
        || b.dead
        || b.activity != "party_companion"
        || b.errand.is_some()
        || !vis.is_tracked(id)
        || vis.is_retaliating(id)
        || rules.pull == Pull::Member(id)
        || vis.orders.motion(id, now as i64) != Motion::Follow
        || vis.pve.get(&id).is_some_and(|p| {
            p.casting()
                || p.resting
                || now < p.next_action_ms
                || p.target_npc_id
                    .is_some_and(|t| state.npc_world.npcs.get(&t).is_some_and(|n| !n.dead))
        })
    {
        return None;
    }
    let s = state.hot_world.get_entity(id as u32)?;
    let d = (s.x as f64 - at.x as f64).hypot(s.y as f64 - at.y as f64);
    (s.flags & FLAG_ALIVE != 0
        && s.hp > 0.
        && d <= js::PARTY_GROUND_LOOT_LEASH_RADIUS
        && (s.z - at.z as f32).abs() <= 500.)
        .then_some(d)
}

pub(super) fn prepare(state: &mut WorldState, now: u64) {
    if state.sim.living.bot_visibility.party_loot.0.is_empty() {
        return;
    }
    let mut jobs = std::mem::take(&mut state.sim.living.bot_visibility.party_loot);
    jobs.0.retain(|pid, run| {
        if state.sim.parties.squad(*pid).is_some()
            && let Some(leader) = state.sim.parties.roster_leader(*pid)
        {
            run.leader = leader;
        }
        let Some((current, g)) = state.sim.parties.group_for_char(run.leader) else {
            return false;
        };
        if current != *pid
            || g.roster.leader() != run.leader
            || !g
                .roster
                .members()
                .iter()
                .any(|id| state.sim.living.by_id.contains_key(id))
        {
            return false;
        }
        while let Some(&(ground, deadline)) = run.pending.front() {
            if now >= deadline || !state.ground_items.contains(ground) {
                if now >= deadline {
                    state.sim.living.work.ground_timeouts += 1;
                } else {
                    state.sim.living.work.ground_missing += 1;
                }
                run.pending.pop_front();
                run.blocked.clear();
                run.reset();
                continue;
            }
            if now < run.next {
                return true;
            }
            let item = state.ground_items.get(ground).expect("loot candidate was checked");
            let Some(s) = state.hot_world.get_entity(run.leader as u32) else {
                return false;
            };
            if (s.x as f64 - item.x as f64).hypot(s.y as f64 - item.y as f64)
                > js::PARTY_GROUND_LOOT_LEASH_RADIUS
                || (s.z - item.z as f32).abs() > 500.
            {
                run.reset();
                run.next = now.saturating_add(500);
                return true;
            }
            if run.picker.is_some_and(|id| {
                g.roster.contains(id) && available(state, id, item, now).is_some()
            }) {
                return true;
            }
            run.reset();
            run.blocked
                .retain(|&(id, until)| now < until && g.roster.contains(id));
            run.picker = g
                .roster
                .members()
                .iter()
                .copied()
                .filter(|id| !run.blocked.iter().any(|(other, _)| other == id))
                .filter_map(|id| Some((available(state, id, item, now)?, id)))
                .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
                .map(|(_, id)| id);
            if run.picker.is_none() {
                run.next = now.saturating_add(500);
            } else if !run.blocked.is_empty() {
                state.sim.living.work.ground_reassignments += 1;
            }
            return true;
        }
        false
    });
    state.sim.living.bot_visibility.party_loot = jobs;
}

#[allow(clippy::too_many_arguments)]
pub(super) fn tick(
    world: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    id: i64,
    actor: &BotPveActorSnap,
    now: u64,
    budget: &mut BotPveBudget,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    if state.sim.living.bot_visibility.party_loot.0.is_empty() {
        return false;
    }
    let Some((pid, _)) = state.sim.parties.group_for_char(id) else {
        return false;
    };
    if state
        .sim
        .living
        .bot_visibility
        .party_loot
        .0
        .get(&pid)
        .is_none_or(|r| r.picker != Some(id))
    {
        return false;
    }
    let mut run = state
        .sim
        .living
        .bot_visibility
        .party_loot
        .0
        .remove(&pid)
        .expect("party loot queue was checked");
    let Some(&(ground, _)) = run.pending.front() else {
        return false;
    };
    let Some(item) = state.ground_items.get(ground) else {
        run.advance(now);
        state
            .sim
            .living
            .bot_visibility
            .party_loot
            .0
            .insert(pid, run);
        return false;
    };
    let goal = (item.x, item.y, item.z);
    let reach = ground_items::PICKUP_BASE_REACH + actor.radius.max(0.);
    match run.walk.approach(
        state,
        id,
        actor,
        goal,
        Goal::Interaction(reach),
        now,
        budget,
        out,
    ) {
        Outcome::Moving => {}
        Outcome::Blocked(reason) => {
            reason.trace(
                state,
                id,
                now,
                goal,
                "companion pickup",
                state.sim.living.work.ground_blocked,
            );
            state.sim.living.work.ground_blocked += 1;
            run.blocked.push((id, now.saturating_add(5000)));
            run.reset();
            run.next = now.saturating_add(PVE_MOVE_STEP_INTERVAL_MS);
        }
        Outcome::Arrived => {
            match settlement::claim(world, store, state, pid, id, ground, true, out) {
                settlement::Result::Done => run.advance(now),
                settlement::Result::Retry => {
                    run.reset();
                    run.next = now.saturating_add(100);
                }
                settlement::Result::Decline => {
                    state.sim.living.work.ground_declines += 1;
                    run.reset();
                    run.next = now.saturating_add(1000);
                }
            }
        }
    }
    if !run.pending.is_empty() {
        state
            .sim
            .living
            .bot_visibility
            .party_loot
            .0
            .insert(pid, run);
    }
    true
}

#[cfg(test)]
mod tests;
