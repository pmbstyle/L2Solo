//! A companion on a local errand still belongs to the party. Keep the
//! ordinary C4 actor and its geodata path. The leader, combat, or a new
//! order can interrupt this walk without a remote sale or warehouse debit.
use super::*;
use crate::game_server::{OutboundCmd, WorldState, bots};
use bots::{
    aid,
    companions::orders::{Motion, Service},
};
use l2_bot_ops_core::town_nav as nav;
mod burden;
mod services;
mod shopping;
mod smith;
mod stores;
use burden::Burden;
use services::Task;
use shopping::Basket;

#[derive(Default)]
pub(in crate::game_server::bots) struct Agenda {
    next: i64,
    followers: HashMap<i64, Visit>,
}

#[derive(Default)]
struct Visit {
    leader: i64,
    band: u8,
    checking: i64,
    goal: Option<Counter>,
    basket: Basket,
    seen: i64,
}

#[derive(Clone, Copy)]
struct Counter {
    purpose: Task,
    npc: u32,
    at: Point,
    expires: i64,
    town: &'static str,
}

impl Agenda {
    pub(in crate::game_server::bots) fn goal(&self, id: i64) -> Option<(f32, f32, f32)> {
        let (x, y, z) = self.followers.get(&id)?.goal?.at;
        Some((x as f32, y as f32, z as f32))
    }

    pub(in crate::game_server::bots) fn forget(&mut self, id: i64) {
        self.followers.remove(&id);
    }
}

fn town((x, y, z): Point) -> Option<&'static str> {
    let loc = nav::Loc::new(x.into(), y.into(), z.into());
    if let Some(i) = nav::find_town_by_polygon_index(loc) {
        let t = &nav::TOWNS[i];
        if (t.center.loc_z - loc.loc_z).abs() <= 512. {
            return Some(t.name);
        }
    }
    let t = l2_world_data::restart::closest_town(x, y, Some(z));
    (flat_dist(x.into(), y.into(), t.loc_x.into(), t.loc_y.into()) <= 1500.
        && t.loc_z.abs_diff(z) <= 256)
        .then_some(t.name)
}

fn ready(s: &WorldState, cid: u64, id: i64, now: i64) -> bool {
    let l = &s.sim.living;
    let v = &l.bot_visibility;
    let b = &l.bots[l.by_id[&id]];
    let ms = now.max(0) as u64;
    let c = &s.sessions[&cid];
    c.target_id.is_none_or(|target| target == 0)
        && c.active_trade.is_none()
        && c.buff_offer.is_none()
        && c.active_merchant_trade.is_none()
        && b.karma == 0
        && !b.dead
        && b.activity == "party_companion"
        && b.phase == "hot"
        && b.buffs.can_move(ms)
        && !b.clan_duty()
        && b.errand.is_none()
        && b.afk_shop.is_none()
        && !l.services.booked(id)
        && !v.is_pve_active(id)
        && !v.party_loot.walking(id)
        && !v.party_raids.owns_motion(id)
        && !aid::memory::in_combat(s, id, now)
        && v.orders.motion(id, now) == Motion::Follow
        && [Service::Heal, Service::Buff]
            .into_iter()
            .all(|k| v.orders.requested(id, k, ms).is_none())
        && !l.deliveries.active(id)
        && !l.changing_kit(id)
}

impl Visit {
    fn step(
        &mut self,
        w: &LoadedWorldData,
        s: &mut WorldState,
        who: (u64, i64, bool),
        db: Option<&Arc<Mutex<WorldStore>>>,
        city: Option<&'static str>,
        now: i64,
        out: &mut Vec<OutboundCmd>,
    ) {
        let (cid, id, safe) = who;
        self.seen = now;
        self.basket.enter(city);
        let l = &s.sim.living;
        let slot = l.by_id[&id];
        let b = &l.bots[slot];
        let Some(fill) = Burden::of(w, b) else {
            self.goal = None;
            return;
        };
        fill.tell(s, self.leader, id, self, city.is_some(), out);
        let Some(city) = city.filter(|_| safe && ready(s, cid, id, now)) else {
            self.goal = None;
            return;
        };
        let l = &mut s.sim.living;
        let b = &l.bots[slot];
        // The walk stays local. Do not follow a leader to another town
        // carrying an old order, or take a shortcut across an upper floor.
        if town((b.loc_x, b.loc_y, b.loc_z)) != Some(city) {
            self.goal = None;
            return;
        }
        smith::complete(&mut l.bots[slot], now);
        if self.basket.waiting(w, l, id) {
            return;
        }
        let b = &l.bots[slot];
        if let Some(goal) = self.goal {
            if goal.expires <= now || goal.town != city {
                l.bots[slot].post(situations::Event::VisitFailed);
                self.goal = None;
                self.checking = now.saturating_add(5_000);
                return;
            }
            if distance(b, goal.at) > 150. || b.loc_z.abs_diff(goal.at.2) > 180 {
                return;
            }
            if l.atomic_rows.contains_key(&id) || !b.bag.is_empty() {
                return;
            }
            let done = if matches!(goal.purpose, Task::Market(_)) {
                if l.receipt.is_some() {
                    return;
                }
                !fill.heavy
                    && db.is_some_and(|st| {
                        stores::settle(w, s, st, slot, goal, now, &mut self.basket, out).is_some()
                    })
            } else {
                goal.perform(w, l, slot, fill, &mut self.basket)
            };
            let l = &mut s.sim.living;
            l.bots[slot].post(if done {
                situations::Event::VisitDone
            } else {
                situations::Event::VisitFailed
            });
            if done {
                if !matches!(goal.purpose, Task::Unseal) {
                    l.link_snapshot(id);
                }
                l.work.companion_visits += 1;
            }
            self.checking = now.saturating_add(
                if fill.heavy
                    || (done
                        && matches!(
                            goal.purpose,
                            Task::Outfit(..) | Task::Unseal | Task::Smith(_) | Task::Market(_)
                        ))
                {
                    5_000
                } else {
                    60_000
                },
            );
            self.goal = None;
            return;
        }
        if now < self.checking {
            return;
        }
        self.goal = Counter::plan(w, l, slot, city, now, fill, &self.basket);
        if db.is_some() && !fill.heavy {
            self.goal = stores::plan(w, s, slot, city, now, &self.basket, self.goal);
        }
        self.checking = now.saturating_add(if fill.heavy && self.goal.is_none() {
            300_000
        } else {
            5_000
        });
    }
}

#[cfg(test)]
fn tick(w: &LoadedWorldData, s: &mut WorldState, now: i64, out: &mut Vec<OutboundCmd>) {
    advance(w, s, None, now, out);
}

pub(in crate::game_server) fn advance(
    w: &LoadedWorldData,
    s: &mut WorldState,
    db: Option<&Arc<Mutex<WorldStore>>>,
    now: i64,
    out: &mut Vec<OutboundCmd>,
) {
    if now < s.sim.living.town_visits.next {
        return;
    }
    if !s.sim.living.town_visits.followers.is_empty() {
        // Apply any ready receipts while their destinations are still present.
        s.sim.living.finish_checkpoint(false);
    }
    let mut agenda = std::mem::take(&mut s.sim.living.town_visits);
    agenda.next = now.saturating_add(500);
    // Only actual player-led rosters participate. No sweep of the world
    // population, including when a large realm has just one viewer.
    let mut active = Vec::new();
    for (&cid, c) in &s.sessions {
        let (Some(pid), Some(leader)) = (c.party_id, c.actor.as_ref().map(|a| a.char_id)) else {
            continue;
        };
        let Some((current, g)) = s.sim.parties.group_for_char(leader) else {
            continue;
        };
        if current != pid || g.roster.leader() != leader {
            continue;
        }
        let Some(anchor) = s.hot_world.get_entity(leader as u32) else {
            continue;
        };
        let home = town((
            anchor.x.round() as i32,
            anchor.y.round() as i32,
            anchor.z.round() as i32,
        ));
        let safe = !g.roster.members().iter().any(|&member| {
            s.hot_world
                .get_entity(member as u32)
                .is_some_and(|a| a.hp < a.max_hp * 0.35)
        });
        for &id in g.roster.members() {
            if id != leader
                && !s.char_to_conn.contains_key(&id)
                && let Some(&slot) = s.sim.living.by_id.get(&id)
            {
                let b = &s.sim.living.bots[slot];
                if !b.dead && b.activity == "party_companion" && b.phase == "hot" {
                    active.push((cid, leader, id, home, safe));
                }
            }
        }
    }
    let mut trades = std::collections::HashSet::new();
    if !active.is_empty() {
        trades.extend(
            s.sessions
                .values()
                .filter_map(|c| c.active_trade.as_ref().map(|t| t.partner_char_id)),
        );
    }
    for (cid, leader, id, home, safe) in active {
        let visit = agenda.followers.entry(id).or_default();
        let prior = visit.goal.map(|g| g.at);
        if visit.leader != leader {
            *visit = Visit {
                leader,
                ..Default::default()
            };
        }
        visit.step(
            w,
            s,
            (cid, id, safe && !trades.contains(&id)),
            db,
            home,
            now,
            out,
        );
        if prior != visit.goal.map(|g| g.at) {
            clear_path(&mut s.sim.living, id);
        }
    }
    agenda.followers.retain(|&id, v| {
        if v.seen == now {
            return true;
        }
        if v.goal.is_some() {
            clear_path(&mut s.sim.living, id);
        }
        false
    });
    s.sim.living.town_visits = agenda;
}

fn clear_path(l: &mut LivingWorld, id: i64) {
    if let Some(&slot) = l.by_id.get(&id) {
        l.bots[slot].route.clear();
        l.bot_visibility.companion_next_path_ms.remove(&id);
    }
}

#[cfg(test)]
mod tests;
