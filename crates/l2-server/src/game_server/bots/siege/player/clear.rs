//! Coordinate wall fire across every party on a clear order. A failed
//! firing position cools down for 30 seconds. Short MP or skill recovery
//! must not generate a stream of clan messages.
use super::*;
use crate::game_server::{ConnPhase, OutboundCmd, queue_send};
use fight::{Action, Order, distance, location};
use l2_c4_protocol::game_responses::encode_speak;

#[derive(Default)]
pub(super) struct Watch {
    since: Option<i64>,
    notified: bool,
    moves: HashMap<i64, Approach>,
}
#[derive(Default)]
struct Approach {
    toward: Option<(Point, Point, i64)>,
    failed: Vec<(Point, i64)>,
}
impl Approach {
    fn refresh(&mut self, b: &BotState, now: i64) {
        self.failed.retain(|(_, until)| now < *until);
        let here = location(b);
        if let Some((goal, last, at)) = self.toward {
            if distance(here, goal) < 40. {
                self.toward = None;
            } else if distance(here, last) > 48. {
                self.toward = Some((goal, here, now));
            } else if now - at > 8000 && b.route.is_empty() && b.move_ends_ms <= now {
                self.failed.push((goal, now + 30000));
                self.toward = None;
            }
        }
    }
}

impl Watch {
    pub fn engage(
        &mut self,
        s: &mut WorldState,
        idx: usize,
        t: &targets::Target,
        now: i64,
    ) -> Option<Order> {
        let b = &s.sim.living.bots[idx];
        let here = location(b);
        let approach = self.moves.entry(b.id).or_default();
        approach.refresh(b, now);
        let ranged = l2_bot_ops_core::bot_roles::is_ranged_role(&b.role)
            || l2_bot_ops_core::bot_roles::uses_caster_weapon_combat(&roster::role(b));
        let reach = if ranged {
            screen::reach(b, now.saturating_add(4000) as u64)
        } else {
            0.
        };
        let melee = goals::hand(b);
        let pve = s.sim.living.bot_visibility.pve.get(&b.id);
        let mut choice = None;
        for guard in &t.guards {
            if pve.is_some_and(|p| p.is_blacklisted(guard.id, now as u64)) {
                continue;
            }
            let Some(e) = s.hot_world.get_entity(guard.id).filter(|e| e.hp > 0.) else {
                continue;
            };
            let at = (e.x as i32, e.y as i32, e.z as i32);
            for &p in std::iter::once(&here).chain(guard.points.iter()) {
                if p != here
                    && approach
                        .failed
                        .iter()
                        .any(|(bad, _)| distance(p, *bad) <= 16.)
                {
                    continue;
                }
                let travel = distance(here, p);
                let rank = (p != here, travel as u32, e.hp as u32, guard.id);
                if choice.as_ref().is_some_and(|(best, _)| *best <= rank) {
                    continue;
                }
                let can_melee = melee
                    && guard.ground
                    && distance(p, at) <= 550.
                    && p.2.abs_diff(at.2) <= 140
                    && s.geodata.can_walk_straight(p, at);
                let can_shoot =
                    reach > 0. && distance(p, at) <= reach && s.geodata.has_line_of_sight(p, at);
                if can_melee || can_shoot {
                    let want = if p == here || travel <= 12. {
                        Order::Act(Action::Npc(guard.id))
                    } else {
                        Order::Move(p)
                    };
                    choice = Some((rank, want));
                }
            }
        }
        let (_, want) = choice?;
        if let Order::Move(p) = want {
            if approach.toward.is_none_or(|(goal, _, _)| goal != p) {
                approach.toward = Some((p, here, now));
            }
        } else {
            approach.toward = None;
        }
        Some(want)
    }
}

pub(in crate::game_server::bots::siege) fn advise(
    forces: &mut [Force],
    s: &mut WorldState,
    now: i64,
    out: &mut Vec<OutboundCmd>,
) {
    for i in 0..forces.len() {
        let f = &forces[i];
        let Some(mission) = f
            .task
            .as_ref()
            .filter(|m| matches!(m.order.kind, orders::Kind::Clear | orders::Kind::Golem))
        else {
            continue;
        };
        let key = (f.army.clan, f.army.castle, mission.order.id);
        let same = |g: &&Force| {
            g.task
                .as_ref()
                .is_some_and(|o| (g.army.clan, g.army.castle, o.order.id) == key)
        };
        if forces[..i].iter().any(|g| same(&g)) {
            continue;
        }
        // An order may cover several parties. A working crew in one
        // group also covers the reinforcements in the other groups.
        if mission.order.kind == orders::Kind::Golem {
            if forces.iter().filter(same).any(|g| g.controller.is_some()) {
                for g in forces.iter_mut().filter(|g| same(&&**g)) {
                    for m in &mut g.army.members {
                        if m.status == "siege_waiting_for_engineer" {
                            m.status = "siege_order_golem";
                        }
                    }
                }
            }
            continue;
        }
        let mut speaker = None;
        let mut ranged = false;
        let mut active = false;
        let mut notified = false;
        let mut since = now;
        for g in forces.iter().filter(same) {
            notified |= g.clear.notified;
            since = since.min(g.clear.since.unwrap_or(now));
            for m in &g.army.members {
                if let Some(b) = rosters::bot(s, m.id).filter(|b| !b.dead) {
                    if m.status != "siege_waiting_for_ranged" {
                        active = true;
                    }
                    speaker.get_or_insert(b);
                    ranged |= l2_bot_ops_core::bot_roles::is_ranged_role(&b.role);
                }
            }
        }
        let waiting = !active && speaker.is_some();
        if waiting
            && !notified
            && (!ranged || now - since >= 6000)
            && let Some(b) = speaker
            && let Some(t) = mission.target()
        {
            let text = format!(
                "{}: {} defenders out of reach. We need ranged support!",
                t.row.label,
                t.guards.len()
            );
            let pkt = encode_speak(b.id as i32, 4, &b.name, &text);
            let dest = s
                .sessions
                .iter()
                .filter_map(|(&conn, session)| {
                    (session.phase == ConnPhase::InWorld
                        && session.actor.as_ref().is_some_and(|a| a.clan_id == key.0))
                    .then_some(conn)
                })
                .collect::<Vec<_>>();
            for conn in dest {
                queue_send(&mut s.sessions, conn, &pkt, out);
            }
            notified = true;
        }
        for g in forces.iter_mut().filter(|g| same(&&**g)) {
            if active {
                for m in &mut g.army.members {
                    if m.status == "siege_waiting_for_ranged" {
                        m.status = "siege_clearing_approach";
                    }
                }
            }
            g.clear.notified = notified;
            g.clear.since = waiting.then_some(since);
        }
    }
}
