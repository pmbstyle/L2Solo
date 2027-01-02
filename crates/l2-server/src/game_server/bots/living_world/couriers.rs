//! Live Q501 assignments. The clan journal owns the lasting state. A courier
//! only keeps a short-lived combat goal, recoveries, and one uncredited kill.
use super::*;
use crate::game_server::bots::{bot_visibility, revival};
use crate::game_server::{OutboundCmd, WorldState, alliance};
use l2_clan_core::{
    alliance::{Action, Duty, QUEST_ID, Quest, Stage},
    clan_rules_ext::*,
};
mod action;
mod combat;
mod dispatch;
mod goals;
mod notice;
pub(in crate::game_server::bots) use combat::{chest_target, killed, objective};
pub(in crate::game_server) use dispatch::update;
type Store = Arc<Mutex<WorldStore>>;
type Out = Vec<OutboundCmd>;
type Point = (i32, i32, i32);

#[derive(Clone, Debug)]
pub(in crate::game_server::bots) struct Mission {
    clan: i64,
    started: i64,
    duty: Duty,
    retry: i64,
    recovering: bool,
    wait_revive: bool,
    target: Option<u32>,
    pending: Option<combat::Strike>,
    report: Option<notice::Message>,
}

pub(in crate::game_server) fn public_source(template: u32) -> bool {
    matches!(template, ALLIANCE_NPC_ALTAR | ALLIANCE_NPC_ATHREA)
        || ALLIANCE_HERBS.iter().any(|h| h.npc_id == template)
}

impl BotState {
    pub(in crate::game_server::bots) fn dispatched(&self) -> bool {
        self.fetching() || self.courier
            .as_ref()
            .is_some_and(|m| m.duty != Duty::GuardLeader)
    }
    pub(in crate::game_server::bots) fn awaiting_altar_revive(&self) -> bool {
        self.dead
            && self.courier.as_ref().is_some_and(|m| {
                matches!(m.duty, Duty::WaitForRitual | Duty::Return)
                    && m.clan == self.clan_id
                    && m.wait_revive
            })
    }
    pub(in crate::game_server::bots) fn can_revive(&self, now: i64) -> bool {
        self.dead && (self.respawn_at_ms > now || self.awaiting_altar_revive())
    }
    pub(in crate::game_server::bots) fn courier_recovery(&self) -> Option<bool> {
        self.courier
            .as_ref()
            .filter(|_| self.activity == "alliance")
            .map(|m| m.recovering)
    }
    pub(super) fn enter_courier(&mut self, now: i64) {
        "alliance".clone_into(&mut self.activity);
        "hot".clone_into(&mut self.phase);
        self.activity_started_ms = now;
        stop_bot_movement(self, now);
        reset_bot_resolve_window(self, now);
    }
}

/// Only three journal IDs are looked up. No population or world scan, even
/// when a clan contains both player characters and simulated characters.
pub(in crate::game_server) fn tick(
    w: &LoadedWorldData,
    db: &Store,
    s: &mut WorldState,
    clan: i64,
    now: i64,
    out: &mut Out,
) {
    let Some(q) = s.sim.alliance.trials.get(&clan) else {
        return;
    };
    let [a, b, c] = q.members.as_slice() else {
        return;
    };
    let members = [a.id, b.id, c.id];
    for id in members {
        if s.char_to_conn.contains_key(&id) {
            continue;
        }
        let Some(&slot) = s.sim.living.by_id.get(&id) else {
            continue;
        };
        let Some(q) = s.sim.alliance.trials.get(&clan) else {
            break;
        };
        let duty = q.duty(id, now);
        let Some(duty) = duty else { continue };
        let leader = q.leader_id;
        let started = q.started_at;
        let stage = q.stage;
        let waiting = stage == Stage::Loyalty && matches!(duty, Duty::WaitForRitual | Duty::Return);
        if !dispatch::assign(s, slot, clan, started, duty, waiting, now) {
            continue;
        }
        let online = alliance::online(s, leader);
        let b = &s.sim.living.bots[slot];
        if b.dead {
            if b.awaiting_altar_revive() {
                notice::report(s, slot, leader, notice::Message::Revive, out);
            } else if stage == Stage::Gathering {
                dispatch::town(s, slot, now);
                notice::report(s, slot, leader, notice::Message::Town, out);
            }
            continue;
        }
        if !online {
            dispatch::pause(s, slot, now);
            continue;
        }
        if duty == Duty::GuardLeader {
            notice::report(s, slot, leader, notice::Message::Delivered(stage), out);
            continue;
        }
        if b.courier.as_ref().is_some_and(|m| m.pending.is_some()) {
            action::credit(w, db, s, slot, now, out);
            continue;
        }
        goals::step(w, db, s, slot, leader, duty, now, out);
    }
}

#[cfg(test)]
mod tests;
