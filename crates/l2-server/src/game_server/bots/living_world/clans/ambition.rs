//! The clan leader actually visits each NPC and fights spawned monsters.
//! A long journey uses an ordinary itinerary. Only an active encounter
//! requires a live actor when there are no viewers.
use super::*;
use crate::game_server::{OutboundCmd, WorldState, npc_world};
use l2_bot_ai_planning_core::clan_quest_buffs::{
    AMBITION_BOT_MIN_LEVEL, AMBITION_MANAGER_NPC, AmbitionEngine,
};
use l2_clan_core::clan_rules_ext::{AMBITION_ID, AMBITION_KILL_NPCS, AMBITION_NPC};
use l2_cold_world_core::rewards::quest_rates;
mod action;
mod battle;
mod journal;
pub(in crate::game_server) fn public_source(template: u32) -> bool {
    AMBITION_KILL_NPCS.contains(&template)
        || AMBITION_NPC.iter().any(|&(_, t)| t == template)
        || template == AMBITION_MANAGER_NPC
}
pub(in crate::game_server::bots) use battle::{hit, objective, quest_target};
pub(in crate::game_server::bots) use journal::Journal;
use journal::Spawn;

const TIMEOUT: i64 = 900_000;
const CHECK: i64 = 30_000;
const QID: i32 = AMBITION_ID as i32;

#[derive(Default)]
pub(in crate::game_server::bots) struct Board {
    actors: Vec<usize>,
    next: i64,
    cursor: usize,
    engine: AmbitionEngine,
    in_field: bool,
}

impl Board {
    pub(in crate::game_server::bots) fn idle(&self) -> bool {
        !self.in_field
    }
}

impl BotState {
    pub(in crate::game_server::bots) fn ambition_recovery(&self) -> Option<bool> {
        self.ambition
            .as_ref()
            .filter(|q| q.active && self.activity == "ambition")
            .map(|q| q.recovering)
    }
    pub(in crate::game_server::bots) fn on_ambition(&self) -> bool {
        self.ambition.as_ref().is_some_and(|q| q.active)
    }
    /// Releasing a dead quest owner clears the live encounter but cannot
    /// start a walk. A normal restart or a resurrection completes that
    /// handoff. A hall restart already supplies its own itinerary.
    pub(in crate::game_server::bots) fn leave_failed_quest(&mut self, now: i64) {
        if self.activity == "ambition"
            && !self.dead
            && !self.on_ambition()
            && self.party_id.is_none()
        {
            economy::march(self, (self.spot_x, self.spot_y, self.spot_z), now);
        }
    }
    pub(in crate::game_server::bots::living_world) fn enter_ambition(&mut self, now: i64) {
        "ambition".clone_into(&mut self.activity);
        "hot".clone_into(&mut self.phase);
        self.activity_started_ms = now;
        stop_bot_movement(self, now);
        reset_bot_resolve_window(self, now);
    }
}

impl LivingWorld {
    pub(in crate::game_server::bots::living_world) fn restore_ambition(&mut self, now: i64) {
        self.ambition = Board::default();
        for (i, b) in self.bots.iter_mut().enumerate() {
            if b.on_ambition() {
                self.ambition.actors.push(i);
                if !b.dead
                    && b.party_id.is_none()
                    && b.errand.is_none()
                    && matches!(b.activity.as_str(), "hunting" | "ambition" | "traveling")
                {
                    b.enter_ambition(now);
                    self.ambition.in_field = true;
                }
            } else {
                b.leave_failed_quest(now);
            }
        }
    }

    /// Take over only at an idle handoff. No boss squad, transaction,
    /// queued party hit or human invitation may be abandoned mid-action.
    fn applicant(&self, i: usize, c: &SimClan, now: i64) -> bool {
        let b = &self.bots[i];
        b.clan_id == c.id
            && b.level >= AMBITION_BOT_MIN_LEVEL as i32
            && b.war_ready(false)
            && b.activity == "hunting"
            && !b.clan_duty()
            && !self.services.booked(b.id)
            && b.observing_raid.is_none()
            && (b.party_id.is_none() || self.hunting_party(b.id).is_some())
            && !self.bot_visibility.is_tracked(b.id)
            && !self.bot_visibility.is_retaliating(b.id)
            && b.kill_progress <= 0.
            && b.hunt.as_ref().is_none_or(|h| !h.engaged())
            && b.ambition
                .as_ref()
                .is_none_or(|q| q.clan != c.id || now >= q.retry)
            && (b.spare(3870) == 0 || clan_level_requirement(4).is_some_and(|req| b.sp >= req.sp))
    }

    fn assign_ambition(&mut self, board: &mut Board, store: &Mutex<WorldStore>, now: i64) {
        if now < board.next || self.clans.is_empty() {
            return;
        }
        board.next = now.saturating_add(1_000);
        for _ in 0..self.clans.len() {
            let ci = board.cursor % self.clans.len();
            board.cursor = ci + 1;
            let c = &self.clans[ci];
            if c.level != 4 {
                continue;
            }
            let Some(&i) = self.by_id.get(&c.leader_id) else {
                continue;
            };
            if !self.applicant(i, c, now) {
                continue;
            }
            let Ok(db) = store.try_lock() else { return };
            if !c.account().autonomous(&db).unwrap_or(false) {
                continue;
            }
            drop(db);
            let clan = c.id;
            if let Some(members) = self.hunting_party(c.leader_id).map(|m| m.to_vec()) {
                for id in members {
                    self.link_snapshot(id)
                }
            }
            self.detach_bot_from_party(i);
            let b = &mut self.bots[i];
            let mut q = b
                .ambition
                .take()
                .filter(|q| q.clan == clan)
                .unwrap_or_else(|| Box::new(Journal::new(clan, now)));
            q.checked = now;
            q.next = now;
            q.progress = now;
            q.active = true;
            q.supply = (q.cond < 13 && b.spare(3870) == 0).then_some(0);
            b.ambition = Some(q);
            b.enter_ambition(now);
            board.actors.push(i);
            self.work.ambition_quests += 1;
            break;
        }
    }
}

fn release(
    state: &mut WorldState,
    board: &mut Board,
    i: usize,
    now: i64,
    out: &mut Vec<OutboundCmd>,
) {
    let l = &mut state.sim.living;
    let b = &mut l.bots[i];
    let id = b.id;
    if let Some(q) = &mut b.ambition {
        if b.dead {
            l.work.ambition_deaths += 1;
            let (snapshot, items) = b
                .ambition
                .as_ref()
                .expect("ambition quest is active")
                .inputs(b);
            let mut expense = Bag::default();
            let magic = b.profile.as_ref().is_some_and(|p| p.tactics.rest_mana);
            let _ = expense.charge(b, magic);
            let death =
                board
                    .engine
                    .record_death(id, &snapshot, &items, expense.is_empty(), now as f64);
            b.ambition.as_mut().expect("ambition quest is active").retry =
                death.backoff_until as i64;
        } else {
            q.retry = now.saturating_add(CHECK);
        }
    }
    if let Some(q) = &mut b.ambition {
        q.active = false;
        q.target = None;
        q.guardian = None;
        q.owned.clear();
        q.at_manager = false;
        q.recovering = false;
    }
    if b.party_id.is_none() && matches!(b.activity.as_str(), "ambition" | "traveling") {
        b.errand = None;
        "ambition".clone_into(&mut b.activity);
        b.leave_failed_quest(now);
    }
    l.bot_visibility.pve.remove(&id);
    npc_world::clear_quest_spawns_for_owner(state, id, Some(QID), None, out);
}

fn advance(
    world: &LoadedWorldData,
    store: &Mutex<WorldStore>,
    state: &mut WorldState,
    i: usize,
    now: i64,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let l = &state.sim.living;
    let b = &l.bots[i];
    let Some(q) = b.ambition.as_ref().filter(|q| q.active) else {
        return false;
    };
    if !state.sim.config.clan_simulation.enabled
        || b.dead
        || b.party_id.is_some()
        || b.clan_id != q.clan
        || b.level < AMBITION_BOT_MIN_LEVEL as i32
        || b.karma > 0
        || !matches!(b.activity.as_str(), "ambition" | "traveling")
        || state.char_to_conn.contains_key(&b.id)
        || b.observing_raid.is_some()
        || l.services.booked(b.id)
    {
        return false;
    }
    if now < q.next {
        return true;
    }
    let Some(ci) = l
        .clans
        .iter()
        .position(|c| c.id == q.clan && c.leader_id == b.id && c.level == 4)
    else {
        return false;
    };
    if q.checked == 0 || now.saturating_sub(q.checked) >= CHECK {
        let Ok(db) = store.try_lock() else {
            return true;
        };
        match l.clans[ci].account().autonomous(&db) {
            Ok(true) => state.sim.living.bots[i].ambition.as_mut().expect("ambition quest is active").checked = now,
            Ok(false) => return false,
            Err(_) => return true,
        }
    }
    let l = &mut state.sim.living;
    let b = &mut l.bots[i];
    let q = b.ambition.as_mut().expect("ambition quest is active");
    q.next = now.saturating_add(500);
    if b.errand.is_some() {
        q.progress = now;
        return true;
    }
    if b.activity != "ambition" {
        return false;
    }
    if l.bot_visibility.is_retaliating(b.id) {
        return true;
    }
    if now.saturating_sub(q.progress) > TIMEOUT {
        l.work.ambition_waits += 1;
        return false;
    }
    if let Some(mut next) = q.supply.take()
        && !l.bot_visibility.is_pve_active(b.id)
        && economy::quest_supply(world, &mut l.suppliers, b, &mut next, now)
    {
        b.ambition.as_mut().expect("ambition quest is active").supply = Some(next);
        l.work.shopping_trips += 1;
        l.work.ambition_supply_trips += 1;
        return true;
    }
    action::step(world, store, state, i, ci, now, out)
}

pub(in crate::game_server) fn tick(
    world: &LoadedWorldData,
    store: &Mutex<WorldStore>,
    state: &mut WorldState,
    now: i64,
    out: &mut Vec<OutboundCmd>,
) {
    let enabled = state.sim.config.clan_simulation.enabled;
    let l = &mut state.sim.living;
    if !l.initialized
        || (l.ambition.actors.is_empty()
            && (!enabled || l.clans.is_empty() || now < l.ambition.next))
    {
        return;
    }
    let mut board = std::mem::take(&mut l.ambition);
    if enabled {
        l.assign_ambition(&mut board, store, now)
    }
    let mut actors = std::mem::take(&mut board.actors);
    board.in_field = false;
    actors.retain(|&i| {
        if !advance(world, store, state, i, now, out) {
            release(state, &mut board, i, now, out);
            return false;
        }
        board.in_field |= state.sim.living.bots[i].activity == "ambition";
        true
    });
    board.actors = actors;
    state.sim.living.ambition = board;
}

#[cfg(test)]
mod tests;
