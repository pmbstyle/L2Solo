//! BotSiegeTravel. Walk hand-authored roads, then short geodata legs.
//! Recheck gate closures before paying each individual fare. Recovery is
//! limited to a safe rally point outside the keep and never breaks combat.
use super::super::loot::Bag;
use super::*;
use crate::game_server::teleport::gatekeeper_destination;
use castle::transport;
use fight::{Action, Order, distance, formation, location};
use goals::pos;
use l2_bot_travel_core::travel_ways::{TOWNS, get_closest_town_idx, landing_town_idx};
mod routes;
use routes::Map;
const STALL: i64 = 90_000;
pub(super) const LIMIT: i64 = 600_000;
const WAIT: Order = Order::Act(Action::Wait);
const SCROLL: u32 = 736;

fn city(i: usize) -> Point {
    let t = &TOWNS[i];
    (t.loc_x as i32, t.loc_y as i32, t.loc_z as i32)
}
#[derive(Clone, Copy)]
enum Step {
    Gate(u32, u32),
    Road(usize, usize),
    Walk(Point),
    Escape(Point, Point, i64),
    Direct,
}

#[derive(Default)]
pub(super) struct Roads {
    map: Option<Map>,
    pub camp: Option<Point>,
    landings: Vec<Point>,
    sampled: Option<i64>,
}

#[derive(Default)]
pub(super) struct Journey {
    pub started: Option<i64>,
    moved: i64,
    last: Point,
    plan: Option<Step>,
    next_rally: i64,
    restart: bool,
    gate: Option<u32>,
}

impl Journey {
    pub fn restart(&mut self) {
        *self = Self {
            restart: true,
            ..Default::default()
        };
    }
    fn gate(&mut self, s: &mut WorldState, npc: u32, here: Point) -> Option<Point> {
        let matches = |id: u32, s: &WorldState| {
            let n = s.npc_world.npcs.get(&id)?;
            if n.dead || n.template.self_id != npc {
                return None;
            }
            let snap = s.hot_world.get_entity(id)?;
            let p = (snap.x as i32, snap.y as i32, snap.z as i32);
            (distance(here, p) <= 3000.).then_some(p)
        };
        if let Some(p) = self.gate.and_then(|id| matches(id, s)) {
            return Some(p);
        }
        self.gate = s
            .hot_world
            .query_npcs_in_radius(here.0 as f64, here.1 as f64, 3000.)
            .into_iter()
            .filter_map(|id| Some((distance(here, matches(id, s)?) as i64, id)))
            .min()
            .map(|p| p.1);
        matches(self.gate?, s)
    }

    fn choose(&mut self, s: &mut WorldState, idx: usize, map: &mut Map, now: i64) -> Step {
        let b = &s.sim.living.bots[idx];
        let p = location(b);
        if b.karma > 0 || distance(p, map.camp) < 1400. {
            return Step::Direct;
        }
        let (x, y, z) = (p.0 as f64, p.1 as f64, p.2 as f64);
        let closest = get_closest_town_idx(x, y, z);
        let town = city(closest);
        let near = distance(p, town);
        map.refresh(s);
        if near < 2200.
            && let Some(step) = map.from_town(closest, p, b)
        {
            return step;
        }
        if let Some(step) = map.landing(p).or_else(|| map.resume(s, p)) {
            return step;
        }
        let b = &s.sim.living.bots[idx];
        if near <= 6000. && near >= 2200. && map.from_town(closest, town, b).is_some() {
            return Step::Walk(town);
        }
        if near > 2200. && distance(p, map.camp) > 8000. && b.spare(SCROLL) > 0 {
            let landing = landing_town_idx(x, y, z);
            let to = city(landing);
            if map.from_town(landing, to, b).is_some() {
                return Step::Escape(p, to, now + 20_000);
            }
        }
        Step::Direct
    }

    fn recover(
        &mut self,
        s: &mut WorldState,
        idx: usize,
        cid: u32,
        camp: Point,
        now: i64,
        roads: &mut Roads,
    ) -> bool {
        self.next_rally = now + 10_000;
        let l = &s.sim.living;
        let actor = l.bots[idx].id;
        // Query the local spatial index once per rally wave. A teleport may
        // precede AoI synchronisation, so reserve the new landing immediately.
        if roads.sampled != Some(now) {
            roads.sampled = Some(now);
            roads.landings.clear();
            for id in s
                .hot_world
                .query_actors_in_radius(camp.0 as f64, camp.1 as f64, 1500.)
            {
                if let Some(p) = s.hot_world.get_entity(id) {
                    roads.landings.push((p.x as i32, p.y as i32, p.z as i32));
                }
            }
        }
        for ring in 0..24 {
            let radius = (64 + ring * 56) as f64;
            for k in 0..32 {
                let angle = (actor + k).rem_euclid(32) as f64 * std::f64::consts::TAU / 32.;
                let p = (
                    camp.0 + (radius * angle.cos()).round() as i32,
                    camp.1 + (radius * angle.sin()).round() as i32,
                    camp.2,
                );
                if !transport::safe_rally(cid, p)
                    || roads.landings.iter().any(|&a| distance(a, p) < 48.)
                    || !s.geodata.is_walkable_stand_point(p.0, p.1, p.2)
                {
                    continue;
                }
                roads.landings.push(p);
                restart::teleport(&mut s.sim.living, idx, p, now);
                self.plan = Some(Step::Direct);
                self.moved = now;
                self.last = p;
                return true;
            }
        }
        false
    }

    pub fn interrupt(&mut self) {
        if matches!(self.plan, Some(Step::Escape(..))) {
            self.plan = None
        }
    }

    pub fn march(
        &mut self,
        s: &mut WorldState,
        idx: usize,
        route: &Campaign,
        roads: &mut Roads,
        urgent: bool,
        now: i64,
    ) -> Order {
        let b = &s.sim.living.bots[idx];
        let here = location(b);
        let camp = roads.camp.unwrap_or_else(|| pos(route.camp));
        let cid = route.id;
        let destination = formation(camp, b.id, 62);
        let v = &s.sim.living.bot_visibility;
        if b.dead || v.is_retaliating(b.id) || v.pve.get(&b.id).is_some_and(|p| p.engaged()) {
            self.interrupt();
            return WAIT;
        }
        let fresh = self.started.is_none();
        let since = *self.started.get_or_insert(now);
        if fresh || distance(here, self.last) >= 64. {
            self.last = here;
            self.moved = now;
        }
        let in_field = transport::field(cid, here);
        if transport::safe_rally(cid, here) && distance(here, camp) <= 1400. {
            self.plan = Some(Step::Direct);
            return Order::Move(destination);
        }
        let late = now - since >= LIMIT || now - self.moved >= STALL;
        if now >= self.next_rally
            && (late || (fresh && !self.restart && urgent && !in_field))
            && self.recover(s, idx, cid, camp, now, roads)
        {
            return WAIT;
        }
        let map = roads.map.get_or_insert_with(|| {
            let mut m = Map::new(route);
            m.camp = camp;
            m
        });
        let step = self.plan.unwrap_or_else(|| self.choose(s, idx, map, now));
        self.plan = Some(step);
        let b = &s.sim.living.bots[idx];
        match step {
            Step::Road(r, mut i) => {
                let road = &map.roads[r];
                while let Some(&p) = road.waypoints.get(i) {
                    let p = pos(p);
                    if distance(here, p) >= 24. {
                        self.plan = Some(Step::Road(r, i));
                        return Order::Move(p);
                    }
                    i += 1;
                }
                self.plan = if road.key == "floran_to_dion" {
                    None
                } else {
                    Some(Step::Direct)
                };
                WAIT
            }
            Step::Gate(npc, dest) => {
                let Some(d) = gatekeeper_destination(&s.sim.living.teleports, npc, dest).filter(|&d| {
                    b.karma == 0
                        && d.price >= 0
                        && d.price <= b.adena
                        && !transport::blocked(s, npc, d, Some(cid))
                }) else {
                    self.plan = None;
                    self.gate = None;
                    return WAIT;
                };
                let Some(at) = self.gate(s, npc, here) else {
                    self.plan = map.landing(here).or(Some(Step::Direct));
                    return WAIT;
                };
                if distance(here, at) > 150. {
                    return Order::Move(at);
                }
                let to = (d.loc_x, d.loc_y, d.loc_z);
                s.sim.living.bots[idx].adena -= d.price;
                restart::teleport(&mut s.sim.living, idx, to, now);
                self.plan = map.landing(to);
                self.gate = None;
                WAIT
            }
            Step::Walk(to) => {
                if distance(here, to) < 2200. {
                    self.plan = None;
                    WAIT
                } else {
                    Order::Move(to)
                }
            }
            Step::Escape(from, to, finish) => {
                if here != from || b.karma != 0 || b.spare(SCROLL) <= 0 {
                    self.plan = None;
                } else if now >= finish {
                    self.plan = None;
                    let mut cost = Bag::default();
                    if cost.spend(b, SCROLL, 1) {
                        s.sim.living.bots[idx].spend_bag(cost);
                        restart::teleport(&mut s.sim.living, idx, to, now);
                    }
                }
                WAIT
            }
            Step::Direct => Order::Move(destination),
        }
    }
}

#[cfg(test)]
mod tests;
