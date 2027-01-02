//! BotSiegeTargets.selectRival. Prioritize sealing and summoning, pressure
//! on the leader, then healers and casters. Share focus among four attackers.
use super::*;
use crate::game_server::arena;
use assembly::Member;
use castle::SiegeFaction as Side;
use fight::{Action, Order, distance, formation, location};
use opposition::Field;
use std::cmp::Reverse;

#[derive(Clone, Copy)]
pub(super) struct Policy {
    pub cid: u32,
    pub side: Side,
    pub leader: i64,
    pub toward: Option<Point>,
    pub post: Option<Point>,
    pub defend_seal: bool,
    pub from_wall: bool,
}

fn in_path(a: Point, b: Point, p: Point) -> bool {
    let (dx, dy) = ((b.0 - a.0) as f64, (b.1 - a.1) as f64);
    let (x, y) = ((p.0 - a.0) as f64, (p.1 - a.1) as f64);
    let t = (dx * x + dy * y) / (dx * dx + dy * dy);
    (0.0..=1.0).contains(&t) && (x - t * dx).hypot(y - t * dy) <= 300.
}

pub fn range(b: &BotState, now: u64) -> f64 {
    let Some(p) = &b.profile else { return 40. };
    let mut r = p.attack_range + 12.;
    if let Some(a) = p.tactics.attack(b, b.hp, b.mp, p.stats.p_atk, false, |id| {
        b.buffs.available(id, now)
    }) {
        r = r.max(a.skill.range)
    }
    r
}

impl Field {
    pub fn intercept(
        &self,
        s: &mut WorldState,
        idx: usize,
        m: &Member,
        policy: Policy,
        now: i64,
    ) -> Option<Order> {
        if self.actors.is_empty() {
            return None;
        }
        let l = &s.sim.living;
        let b = &l.bots[idx];
        let here = location(b);
        let origin = self
            .actors
            .iter()
            .find(|a| a.id == m.id && a.cid == policy.cid)?;
        let protect = policy.leader;
        let focus = l.bot_visibility.focus(b.id);
        let healer = origin.priority == 3;
        let mut best = None;
        let mut weapon = None;
        for t in &self.actors {
            if t.cid != policy.cid || !t.opposes(b.clan_id, policy.side) {
                continue;
            }
            let range3 = distance(here, t.at);
            let d = if policy.from_wall {
                ((here.0 - t.at.0) as f64).hypot((here.1 - t.at.1) as f64)
            } else {
                range3
            };
            if d > 950. || policy.post.is_some_and(|p| distance(p, t.at) > 1050.) {
                continue;
            }
            let casting = policy.defend_seal && t.cast == rules::SEAL as u32;
            let deploying = matches!(t.cast, 13 | 299);
            let threatened = t.focus == Some(protect);
            let attacked = t.focus == Some(b.id);
            let busy = self.claims.get(&(b.clan_id, t.id)).copied().unwrap_or(0)
                >= 4 + usize::from(focus == Some(t.id));
            if let Some(goal) = policy.toward
                && !casting
                && !deploying
                && !threatened
                && (busy
                    || (d > 220.
                        && (distance(goal, t.at) >= distance(goal, here)
                            || !in_path(here, goal, t.at))))
            {
                continue;
            }
            if healer && !casting && !deploying && !attacked {
                continue;
            }
            let rank = (
                !casting,
                !deploying,
                !threatened,
                Reverse(t.priority),
                busy,
                !attacked,
                focus != Some(t.id),
                t.vitality,
                d as u32,
                t.id,
            );
            if best.as_ref().is_some_and(|(score, _)| *score <= rank) {
                continue;
            }
            let reach = *weapon.get_or_insert_with(|| range(b, now as u64));
            let in_range = d <= reach && (reach > 140. || here.2.abs_diff(t.at.2) <= 120);
            if !in_range && (policy.from_wall || healer || here.2.abs_diff(t.at.2) > 300) {
                continue;
            }
            if !arena::check_arena_interaction(s, m.id as u32, t.id as u32).0 {
                continue;
            }
            if !s.geodata.has_line_of_sight(here, t.at) {
                continue;
            }
            let order = if in_range {
                Order::Act(Action::Rival(t.id))
            } else {
                Order::Move(formation(t.at, m.id, 16))
            };
            best = Some((rank, order));
        }
        best.map(|(_, order)| order)
    }
}
