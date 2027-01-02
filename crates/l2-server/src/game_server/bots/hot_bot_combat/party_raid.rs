//! Live player-led raids. Engagement belongs to a party and its commander,
//! never to an NPC template or the global autonomous raid simulation.
//! Rebuild one set of orders before any of its members acts in this tick.
use super::*;
use crate::game_server::bots::{
    companions::orders::{Pull, Rules},
    living_world::{BotState, raids},
};
use l2_bot_party_core::raid_safety_retreat as js;
use std::collections::{HashMap, HashSet};

mod activity;
mod chatter;
pub(in crate::game_server) use chatter::defeated;
mod fight;
mod group;
mod movement;
pub(super) use movement::guide;
mod plan;
#[cfg(test)]
mod tests;

use activity::{Hit, Target};
use fight::{Fight, Phase};
use group::{Member, Team};
use plan::{Goal, Order};

type Point = (i32, i32, i32);

fn point(s: &WorldState, id: u32) -> Option<Point> {
    s.hot_world.get_entity(id).map(|v| support::point(&v))
}

fn distance(a: Point, b: Point) -> f64 {
    f64::from(a.0.abs_diff(b.0))
        .hypot(f64::from(a.1.abs_diff(b.1)))
        .hypot(f64::from(a.2.abs_diff(b.2)))
}

#[derive(Default)]
pub(in crate::game_server::bots) struct Board {
    fights: HashMap<u64, Fight>,
    voices: HashMap<u64, chatter::Raid>,
    recent: HashMap<i64, Hit>,
    commands: HashMap<i64, Order>,
    walks: HashMap<i64, movement::Path>,
    blocked: HashMap<u64, (i64, u32)>,
    // Reused between commands, independent of the number of world bots.
    scratch: Team,
    leaders: Vec<(u64, i64)>,
}

impl Board {
    pub(in crate::game_server::bots) fn owns_motion(&self, id: i64) -> bool {
        self.commands.contains_key(&id)
    }

    pub(super) fn taunt_started(&mut self, id: i64, target: u32, now: u64) {
        if let Some(order) = self
            .order(id)
            .filter(|o| o.taunt && o.target() == Some(target))
            && let Some(f) = self.fights.get_mut(&order.main)
        {
            f.taunts.insert(target, now.saturating_add(5000));
        }
    }

    pub(super) fn order(&self, id: i64) -> Option<Order> {
        self.commands.get(&id).copied()
    }

    fn clear(&mut self) {
        self.fights.clear();
        self.voices.clear();
        self.recent.clear();
        self.commands.clear();
        self.walks.clear();
        self.blocked.clear();
    }
}

/// Use landed damage from real players, including their pets. A bot swing
/// or an old NPC contribution must never initiate a new player-directed pull.
pub(in crate::game_server) fn record(s: &mut WorldState, owner: u32, npc: u32) {
    let leader = i64::from(owner);
    if !s.char_to_conn.contains_key(&leader) {
        return;
    }
    let Some((pid, g)) = s.sim.parties.group_for_char(leader) else {
        return;
    };
    if g.roster.leader() != leader {
        return;
    }
    let Some(target) = Target::live(s, npc) else {
        return;
    };
    let at = s.epoch_now_ms().max(0) as u64;
    s.sim
        .living
        .bot_visibility
        .party_raids
        .recent
        .insert(leader, Hit { pid, target, at });
}

pub(super) fn prepare(
    w: &LoadedWorldData,
    s: &mut WorldState,
    now: u64,
    out: &mut Vec<OutboundCmd>,
) {
    if s.char_to_conn.is_empty() {
        s.sim.living.bot_visibility.party_raids.clear();
        return;
    }
    let mut board = std::mem::take(&mut s.sim.living.bot_visibility.party_raids);
    board.leaders.clear();
    board.leaders.extend(
        s.sim
            .parties
            .main_rosters()
            .filter(|&(_, id)| s.char_to_conn.contains_key(&id)),
    );
    if board.leaders.is_empty() {
        board.clear();
        s.sim.living.bot_visibility.party_raids = board;
        return;
    }
    board.commands.clear();
    let online =
        |pid, id| s.sim.parties.roster_leader(pid) == Some(id) && s.char_to_conn.contains_key(&id);
    board.fights.retain(|&p, f| online(p, f.leader));
    board.voices.retain(|&p, v| online(p, v.leader));
    board.blocked.retain(|&p, (id, _)| online(p, *id));
    board
        .recent
        .retain(|&id, h| online(h.pid, id) && h.valid(s, now));
    for n in 0..board.leaders.len() {
        let (pid, id) = board.leaders[n];
        board.sync(w, s, pid, id, now);
        board.speak(s, pid, out);
    }
    board
        .walks
        .retain(|id, _| board.commands.get(id).is_some_and(|o| o.goal.walking()));
    s.sim.living.bot_visibility.party_raids = board;
}

pub(super) fn may_attack(s: &WorldState, id: i64, boss: u32, npc: u32) -> bool {
    let Some((leader, _, _, _, alive)) = party_human_anchor_pos(s, id) else {
        return false;
    };
    if let Some(order) = s.sim.living.bot_visibility.party_raids.order(id) {
        return order.boss == boss && order.target() == Some(npc) && orders_allow(s, id, npc);
    }
    // Before the first party planning pass only an immediate human action
    // can authorize assistance. Damage history is deliberately ignored.
    alive
        && !s.sim.parties.auxiliary_member(id)
        && s.char_to_conn
            .get(&leader)
            .and_then(|conn| s.sessions.get(conn))
            .is_some_and(|c| session_engages_npc(c, npc) || session_engages_npc(c, boss))
}

fn orders_allow(s: &WorldState, id: i64, npc: u32) -> bool {
    let rules = &s.sim.living.bot_visibility.orders;
    !matches!(
        rules.motion(id, s.epoch_now_ms()),
        crate::game_server::bots::companions::orders::Motion::Regroup { .. }
    ) && rules.held_at(id).is_none_or(|(x, y, z)| {
        s.hot_world
            .get_entity(npc)
            .is_some_and(|m| (x - m.x).hypot(y - m.y).hypot(z - m.z) <= 900.)
    })
}
